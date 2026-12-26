"""Backend man TURZX 5.2" cho Astryx.

Gom: render bo cuc widget (PIL), nguon du lieu (Hub cam bien Astryx, quat/bom, mang,
o dia, quota AI, gio), lich su graph, mau co san, va runner nen day khung len man.

Driver USB that nam o `turzx/device.py` (Screen) — dung nguyen giao thuc da kiem
chung tren firmware turzx_0001_0015. Quota AI nam o `turzx/quota.py`.
"""

from __future__ import annotations

import base64
import copy
import hashlib
import io
import json
import math
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import unicodedata
import uuid
from collections import OrderedDict, deque
from datetime import datetime
from functools import lru_cache
from typing import Any

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont, ImageOps

try:
    import numpy as _np
except Exception:  # pragma: no cover
    _np = None

import turzx.quota as quota

# ---------------------------------------------------------------- duong dan --
BASE_DIR = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))
TURZX_DIR = os.path.join(BASE_DIR, "turzx")
TURZX_ASSET_DIR = os.path.join(TURZX_DIR, "assets")
TURZX_FONT_DIR = os.path.join(TURZX_DIR, "fonts")
ASTRYX_ASSET_DIR = os.path.join(BASE_DIR, "assets")
DEFAULT_VIDEO_NAME = "bg_rog.h264"
DEFAULT_VIDEO_PATH = os.path.join(TURZX_ASSET_DIR, DEFAULT_VIDEO_NAME)

CANVAS_SIZES = {"landscape": (1280, 720), "portrait": (720, 1280)}
NATIVE_SIZE = (720, 1280)
FPS_MAX = 10
ROTATE_VALUES = (0, 90, 180, 270)
BACKGROUND_TYPES = ("color", "image", "gif", "video")
FIT_VALUES = ("cover", "contain", "stretch")

RETRY_SECONDS = 5.0
OVERLAY_SECONDS = 1.0
STREAM_VIDEO_FPS = 25
STREAM_QUALITY = 90
FLOW_HIGH_WATER = 3
FLOW_POLL_SECONDS = 0.05
HISTORY_SECONDS = 600
HISTORY_RATE = 1.0

# ---------------------------------------------------------------- phong chu --
FONT_FILES = OrderedDict(
    [
        ("BeVietnamPro-Regular", "BeVietnamPro-Regular.ttf"),
        ("BeVietnamPro-SemiBold", "BeVietnamPro-SemiBold.ttf"),
        ("BeVietnamPro-Bold", "BeVietnamPro-Bold.ttf"),
        ("ChakraPetch-SemiBold", "ChakraPetch-SemiBold.ttf"),
        ("ChakraPetch-Bold", "ChakraPetch-Bold.ttf"),
    ]
)
FONT_IDS = list(FONT_FILES)
DEFAULT_FONT = "BeVietnamPro-Regular"
DEFAULT_NUM_FONT = "ChakraPetch-Bold"


def _font_dirs() -> list[str]:
    dirs = [
        TURZX_FONT_DIR,
        os.path.join(ASTRYX_ASSET_DIR, "fonts"),
        ASTRYX_ASSET_DIR,
        TURZX_ASSET_DIR,
    ]
    return [d for d in dirs if os.path.isdir(d)]


@lru_cache(maxsize=64)
def _font_path(name: str) -> str | None:
    """Tim file .ttf theo ten font trong turzx/fonts hoac assets cua Astryx."""
    if not name:
        return None
    filename = FONT_FILES.get(name, name)
    if not filename.lower().endswith((".ttf", ".otf")):
        filename = filename + ".ttf"
    for d in _font_dirs():
        p = os.path.join(d, filename)
        if os.path.isfile(p):
            return p
    # Tim theo kieu goi khac (khong phan biet hoa thuong)
    low = filename.lower()
    for d in _font_dirs():
        try:
            for fn in os.listdir(d):
                if fn.lower() == low and fn.lower().endswith((".ttf", ".otf")):
                    return os.path.join(d, fn)
        except OSError:
            pass
    return None


@lru_cache(maxsize=256)
def get_font(name: str | None, size: int):
    """Tra Pillow font; fallback font mac dinh cua Pillow neu thieu file."""
    size = max(1, int(size or 1))
    path = _font_path(str(name or "")) or _font_path(DEFAULT_FONT)
    if path:
        try:
            return ImageFont.truetype(path, size)
        except Exception:
            pass
    for fallback in ("BeVietnamPro-Regular.ttf", "DejaVuSans.ttf"):
        fp = _font_path(fallback)
        if fp:
            try:
                return ImageFont.truetype(fp, size)
            except Exception:
                pass
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def fonts() -> list[str]:
    return list(FONT_IDS)


# ---------------------------------------------------------------- mau sac ----
_NAMED_COLORS = {
    "white": (255, 255, 255),
    "black": (0, 0, 0),
    "red": (255, 0, 0),
    "green": (0, 255, 0),
    "blue": (0, 0, 255),
    "gray": (128, 128, 128),
    "grey": (128, 128, 128),
    "transparent": (0, 0, 0),
}


def parse_color(value: Any, default: tuple[int, int, int, int] = (244, 247, 252, 255)) -> tuple[int, int, int, int]:
    """Doi #rgb/#rrggbb/#rrggbbaa, rgb(...) hoac ten mau -> RGBA."""
    if isinstance(value, (tuple, list)):
        try:
            nums = [int(x) for x in value]
            if len(nums) >= 4:
                return tuple(max(0, min(255, x)) for x in nums[:4])  # type: ignore[return-value]
            if len(nums) == 3:
                return (nums[0], nums[1], nums[2], 255)
        except Exception:
            return default
        return default
    s = str(value or "").strip()
    if not s:
        return default
    low = s.lower()
    if low in _NAMED_COLORS:
        r, g, b = _NAMED_COLORS[low]
        return (r, g, b, 0 if low == "transparent" else 255)
    if s.startswith("#"):
        h = s[1:]
        if len(h) == 3:
            h = "".join(ch * 2 for ch in h)
        if len(h) in (6, 8):
            try:
                r = int(h[0:2], 16)
                g = int(h[2:4], 16)
                b = int(h[4:6], 16)
                a = int(h[6:8], 16) if len(h) == 8 else 255
                return (r, g, b, a)
            except ValueError:
                return default
    m = re.match(r"rgba?\(([^)]+)\)", low)
    if m:
        parts = [x.strip() for x in m.group(1).split(",")]
        try:
            r, g, b = (int(float(x)) for x in parts[:3])
            a = 255
            if len(parts) > 3:
                av = float(parts[3].rstrip("%"))
                a = int(round(av * 255)) if av <= 1.0 else int(round(av))
            return (max(0, min(255, r)), max(0, min(255, g)), max(0, min(255, b)), max(0, min(255, a)))
        except Exception:
            return default
    return default


def _color_rgba(value: Any, default_hex: str = "#f4f7fc", alpha: int | None = None) -> tuple[int, int, int, int]:
    c = parse_color(value, parse_color(default_hex))
    if alpha is not None:
        return (c[0], c[1], c[2], max(0, min(255, int(alpha))))
    return c


# Gradient lang kinh ROG Astral: do -> tim -> xanh duong
_PRISM_STOPS = ((255, 10, 43), (138, 43, 226), (0, 180, 255))


def _is_prism_str(value: Any) -> bool:
    return isinstance(value, str) and value.strip().lower() == "prism"


def _is_prism(props: dict[str, Any], color_key: str = "color") -> bool:
    return bool(props.get("prism")) or _is_prism_str(props.get(color_key))


def _prism_color_at(t: float, alpha: int = 255) -> tuple[int, int, int, int]:
    t = max(0.0, min(1.0, float(t)))
    if t <= 0.5:
        u = t * 2.0
        c0, c1 = _PRISM_STOPS[0], _PRISM_STOPS[1]
    else:
        u = (t - 0.5) * 2.0
        c0, c1 = _PRISM_STOPS[1], _PRISM_STOPS[2]
    return (
        int(round(c0[0] + (c1[0] - c0[0]) * u)),
        int(round(c0[1] + (c1[1] - c0[1]) * u)),
        int(round(c0[2] + (c1[2] - c0[2]) * u)),
        max(0, min(255, int(alpha))),
    )


def _make_prism_image(w: int, h: int, direction: str = "horizontal", alpha: int = 255) -> Image.Image:
    """Tao anh RGBA gradient lang kinh Astral (#FF0A2B -> #8A2BE2 -> #00B4FF)."""
    w = max(1, int(w))
    h = max(1, int(h))
    a = max(0, min(255, int(alpha)))
    if _np is not None:
        if direction == "vertical":
            t = _np.linspace(0.0, 1.0, h, dtype=_np.float32)[:, None]
            t = _np.broadcast_to(t, (h, w))
        elif direction == "diagonal":
            xs = _np.linspace(0.0, 1.0, w, dtype=_np.float32)[None, :]
            ys = _np.linspace(0.0, 1.0, h, dtype=_np.float32)[:, None]
            t = (xs + ys) * 0.5
        else:
            t = _np.linspace(0.0, 1.0, w, dtype=_np.float32)[None, :]
            t = _np.broadcast_to(t, (h, w))
        u1 = _np.clip(t * 2.0, 0.0, 1.0)
        u2 = _np.clip((t - 0.5) * 2.0, 0.0, 1.0)
        lo = t <= 0.5
        out = _np.empty((h, w, 4), dtype=_np.uint8)
        for ch in range(3):
            c0, c1, c2 = float(_PRISM_STOPS[0][ch]), float(_PRISM_STOPS[1][ch]), float(_PRISM_STOPS[2][ch])
            v = _np.where(lo, c0 + (c1 - c0) * u1, c1 + (c2 - c1) * u2)
            out[:, :, ch] = _np.clip(v + 0.5, 0, 255).astype(_np.uint8)
        out[:, :, 3] = a
        return Image.fromarray(out, "RGBA")
    img = Image.new("RGBA", (w, h), (0, 0, 0, a))
    d = ImageDraw.Draw(img, "RGBA")
    if direction == "vertical":
        for y in range(h):
            d.line((0, y, w - 1, y), fill=_prism_color_at(y / max(1, h - 1), a))
    else:
        for x in range(w):
            d.line((x, 0, x, h - 1), fill=_prism_color_at(x / max(1, w - 1), a))
    return img


def _make_linear_gradient(
    w: int,
    h: int,
    c1: tuple[int, int, int, int],
    c2: tuple[int, int, int, int],
    direction: str = "horizontal",
    alpha: int = 255,
) -> Image.Image:
    """Tao anh RGBA gradient tuyen tinh tu c1 -> c2."""
    w = max(1, int(w))
    h = max(1, int(h))
    a = max(0, min(255, int(alpha)))
    if _np is not None:
        if direction == "vertical":
            t = _np.linspace(0.0, 1.0, h, dtype=_np.float32)[:, None]
            t = _np.broadcast_to(t, (h, w))
        elif direction == "diagonal":
            xs = _np.linspace(0.0, 1.0, w, dtype=_np.float32)[None, :]
            ys = _np.linspace(0.0, 1.0, h, dtype=_np.float32)[:, None]
            t = (xs + ys) * 0.5
        else:
            t = _np.linspace(0.0, 1.0, w, dtype=_np.float32)[None, :]
            t = _np.broadcast_to(t, (h, w))
        out = _np.empty((h, w, 4), dtype=_np.uint8)
        for ch in range(3):
            v = c1[ch] + (c2[ch] - c1[ch]) * t
            out[:, :, ch] = _np.clip(v + 0.5, 0, 255).astype(_np.uint8)
        out[:, :, 3] = a
        return Image.fromarray(out, "RGBA")
    img = Image.new("RGBA", (w, h), (c1[0], c1[1], c1[2], a))
    d = ImageDraw.Draw(img, "RGBA")
    steps = h if direction == "vertical" else w
    for i in range(steps):
        u = i / max(1, steps - 1)
        col = (
            int(round(c1[0] + (c2[0] - c1[0]) * u)),
            int(round(c1[1] + (c2[1] - c1[1]) * u)),
            int(round(c1[2] + (c2[2] - c1[2]) * u)),
            a,
        )
        if direction == "vertical":
            d.line((0, i, w - 1, i), fill=col)
        else:
            d.line((i, 0, i, h - 1), fill=col)
    return img


# ---------------------------------------------------------------- nguon du lieu --
# key -> (nhan, don vi, nhom). Cac key dong (fan/disk/quota/LEAKSHIELD) bo sung luc doc.
_SOURCE_BASE: OrderedDict[str, tuple[str, str, str]] = OrderedDict(
    [
        ("cpu_temp", ("Nhiệt độ CPU", "°C", "CPU")),
        ("cpu_load", ("Tải CPU", "%", "CPU")),
        ("cpu_power", ("Công suất CPU", "W", "CPU")),
        ("cpu_clock", ("Xung nhịp CPU", "MHz", "CPU")),
        ("cpu_clock_max", ("Xung nhịp CPU cao nhất", "MHz", "CPU")),
        ("gpu_temp", ("Nhiệt độ GPU", "°C", "GPU")),
        ("gpu_load", ("Tải GPU", "%", "GPU")),
        ("gpu_power", ("Công suất GPU", "W", "GPU")),
        ("gpu_clock", ("Xung nhịp GPU", "MHz", "GPU")),
        ("gpu_mem_clock", ("Xung nhịp VRAM", "MHz", "GPU")),
        ("gpu_vram", ("Sử dụng VRAM", "%", "GPU")),
        ("gpu_fan", ("Quạt GPU", "RPM", "GPU")),
        ("ram_temp", ("Nhiệt độ RAM cao nhất", "°C", "RAM")),
        ("ram_temp_1", ("RAM thanh 1", "°C", "RAM")),
        ("ram_temp_2", ("RAM thanh 2", "°C", "RAM")),
        ("ram_load", ("Tải RAM", "%", "RAM")),
        ("ram_used_gb", ("RAM đã dùng", "GB", "RAM")),
        ("ram_total_gb", ("Tổng RAM", "GB", "RAM")),
        ("fan_0", ("Fan #1", "RPM", "Quạt")),
        ("fan_1", ("Fan #2", "RPM", "Quạt")),
        ("fan_2", ("Fan #3", "RPM", "Quạt")),
        ("fan_3", ("Fan #4", "RPM", "Quạt")),
        ("fan_4", ("Fan #5", "RPM", "Quạt")),
        ("fan_5", ("Fan #6", "RPM", "Quạt")),
        ("fan_6", ("Fan #7", "RPM", "Quạt")),
        ("fan_0_pwm", ("PWM Fan #1", "%", "Quạt")),
        ("fan_1_pwm", ("PWM Fan #2", "%", "Quạt")),
        ("fan_2_pwm", ("PWM Fan #3", "%", "Quạt")),
        ("fan_3_pwm", ("PWM Fan #4", "%", "Quạt")),
        ("fan_4_pwm", ("PWM Fan #5", "%", "Quạt")),
        ("fan_5_pwm", ("PWM Fan #6", "%", "Quạt")),
        ("fan_6_pwm", ("PWM Fan #7", "%", "Quạt")),
        ("pump_rpm", ("Bơm", "RPM", "Nước")),
        ("pump_pwm", ("PWM Bơm", "%", "Nước")),
        ("water_temp", ("Nhiệt độ nước", "°C", "Nước")),
        ("water_flow", ("Lưu lượng nước", "l/h", "Nước")),
        ("water_delta", ("Delta CPU–nước", "°C", "Nước")),
        ("leak_pressure", ("Áp suất LEAKSHIELD", "mbar", "Nước")),
        ("leak_temp1", ("Nhiệt độ LEAKSHIELD 1", "°C", "Nước")),
        ("leak_temp2", ("Nhiệt độ LEAKSHIELD 2", "°C", "Nước")),
        ("leak_flow", ("Lưu lượng LEAKSHIELD", "l/h", "Nước")),
        ("leak_pump", ("Bơm LEAKSHIELD", "RPM", "Nước")),
        ("d5_pump", ("Tốc độ bơm D5 NEXT", "RPM", "Nước")),
        ("d5_pump_pct", ("Mức bơm D5 NEXT", "%", "Nước")),
        ("d5_watt", ("Công suất bơm D5 NEXT", "W", "Nước")),
        ("d5_temp", ("Nhiệt độ nước D5 NEXT", "°C", "Nước")),
        ("disk_temp", ("Nhiệt độ SSD cao nhất", "°C", "Ổ đĩa")),
        ("disk_0_temp", ("SSD 1", "°C", "Ổ đĩa")),
        ("disk_1_temp", ("SSD 2", "°C", "Ổ đĩa")),
        ("disk_2_temp", ("SSD 3", "°C", "Ổ đĩa")),
        ("disk_3_temp", ("SSD 4", "°C", "Ổ đĩa")),
        ("disk_read", ("Đọc ổ đĩa", "MB/s", "Ổ đĩa")),
        ("disk_write", ("Ghi ổ đĩa", "MB/s", "Ổ đĩa")),
        ("net_rx", ("Mạng nhận", "MB/s", "Mạng")),
        ("net_tx", ("Mạng gửi", "MB/s", "Mạng")),
        ("fps", ("FPS", "FPS", "FPS")),
        ("quota_claude", ("Claude", "%", "AI")),
        ("quota_claude_5h", ("Claude 5h", "%", "AI")),
        ("quota_claude_tuan", ("Claude tuần", "%", "AI")),
        ("quota_chatgpt", ("GPT Plus", "%", "AI")),
        ("quota_chatgpt_5h", ("GPT Plus 5h", "%", "AI")),
        ("quota_chatgpt_tuan", ("GPT Plus tuần", "%", "AI")),
        ("quota_chatgptbiz", ("GPT Biz", "%", "AI")),
        ("quota_chatgptbiz_5h", ("GPT Biz 5h", "%", "AI")),
        ("quota_chatgptbiz_tuan", ("GPT Biz tuần", "%", "AI")),
        ("quota_gemini", ("Gemini", "%", "AI")),
        ("quota_gemini_5h", ("Gemini 5h", "%", "AI")),
        ("quota_gemini_tuan", ("Gemini tuần", "%", "AI")),
        ("quota_opencode", ("DeepSeek", "%", "AI")),
        ("quota_opencode_5h", ("DeepSeek 5h", "%", "AI")),
        ("quota_opencode_tuan", ("DeepSeek tuần", "%", "AI")),
        ("quota_opencode_thang", ("DeepSeek tháng", "%", "AI")),
    ]
)

_HUB_CPU = "[Tổng hợp] CPU Package (Tctl/Tdie)"
_HUB_RAM = "[Tổng hợp] RAM nóng nhất (SPD Hub)"
_HUB_FPS = "[Tổng hợp] FPS (game đang chạy)"
_HUB_WATER = "[Tổng hợp] Nhiệt nước làm mát"


def source_meta(key: str) -> tuple[str, str, str]:
    """(nhan, don vi, nhom) cho mot key; ho tro key dong."""
    key = str(key or "")
    if key in _SOURCE_BASE:
        return _SOURCE_BASE[key]
    m = re.fullmatch(r"fan_(\d+)(_pwm)?", key)
    if m:
        idx = int(m.group(1))
        if m.group(2):
            return (f"PWM Fan #{idx + 1}", "%", "Quạt")
        return (f"Fan #{idx + 1}", "RPM", "Quạt")
    m = re.fullmatch(r"disk_(\d+)_temp", key)
    if m:
        return (f"SSD {int(m.group(1)) + 1}", "°C", "Ổ đĩa")
    if key.startswith("quota_"):
        rest = key[len("quota_"):]
        pool = rest.split("_", 1)[0]
        names = {
            "claude": "Claude",
            "chatgpt": "GPT Plus",
            "chatgptbiz": "GPT Biz",
            "gemini": "Gemini",
            "opencode": "DeepSeek",
        }
        name = names.get(pool, pool.capitalize() or "Quota")
        suffix = rest[len(pool):].lstrip("_")
        if suffix:
            return (f"{name} {suffix}", "%", "AI")
        return (name, "%", "AI")
    if key.startswith("hwinfo_"):
        return ("HWiNFO", "", "Nước")
    return (key.replace("_", " ").capitalize() or "Nguồn", "", "Khác")


def _to_float(value: Any) -> float | None:
    """Lay so tu gia tri thuong / tuple (gia tri, don vi) / dict {value, unit}."""
    if isinstance(value, dict):
        value = value.get("value")
    elif isinstance(value, (tuple, list)) and len(value) >= 2 and isinstance(value[1], str):
        value = value[0]
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, (int, float)):
        v = float(value)
        return v if math.isfinite(v) else None
    if isinstance(value, str):
        s = value.strip().replace("%", "").replace("\u00a0", "").replace(",", ".")
        try:
            v = float(s)
            return v if math.isfinite(v) else None
        except ValueError:
            return None
    return None


def _unit_from(value: Any) -> str:
    if isinstance(value, dict):
        return str(value.get("unit") or "")
    if isinstance(value, (tuple, list)) and len(value) >= 2 and isinstance(value[1], str):
        return value[1]
    return ""


def _slug(text: Any) -> str:
    s = str(text or "").strip().lower().replace("đ", "d")
    s = unicodedata.normalize("NFD", s)
    s = "".join(c for c in s if not unicodedata.combining(c))
    s = "".join(c for c in s if c.isalnum() or c == "_")
    return s or "x"


# ---------------------------------------------------------------- kieu widget --
def _prop(key, label, kind, default=None, options=None):
    p = {"key": key, "label": label, "kind": kind, "default": default}
    if options is not None:
        p["options"] = list(options)
    return p


_ALIGN_OPTS = ["left", "center", "right"]
_VALIGN_OPTS = ["top", "middle", "bottom"]
_FIT_OPTS = ["contain", "cover", "stretch"]

WIDGET_TYPES: list[dict[str, Any]] = [
    {
        "type": "text",
        "label": "Chữ",
        "default_size": [240, 60],
        "props": [
            _prop("text", "Nội dung", "text", "Chữ"),
            _prop("size", "Cỡ chữ", "number", 32),
            _prop("font", "Phông", "font", DEFAULT_FONT, FONT_IDS),
            _prop("color", "Màu", "color", "#f4f7fc"),
            _prop("align", "Căn ngang", "select", "left", _ALIGN_OPTS),
            _prop("valign", "Căn dọc", "select", "middle", _VALIGN_OPTS),
            _prop("glow", "Phát sáng (px)", "number", 0),
            _prop("glow_color", "Màu phát sáng", "color", ""),
            _prop("letter_spacing", "Giãn chữ (px)", "number", 0),
        ],
    },
    {
        "type": "value",
        "label": "Giá trị",
        "default_size": [240, 120],
        "props": [
            _prop("source", "Nguồn", "source", "cpu_temp"),
            _prop("label", "Nhãn", "text", ""),
            _prop("show_label", "Hiện nhãn", "bool", True),
            _prop("decimals", "Số lẻ", "number", 1),
            _prop("unit", "Đơn vị (ghi đè)", "text", ""),
            _prop("size", "Cỡ số", "number", 48),
            _prop("label_size", "Cỡ nhãn", "number", 16),
            _prop("font", "Phông số", "font", DEFAULT_NUM_FONT, FONT_IDS),
            _prop("label_font", "Phông nhãn", "font", DEFAULT_FONT, FONT_IDS),
            _prop("color", "Màu", "color", "#f4f7fc"),
            _prop("label_color", "Màu nhãn", "color", "#8491a6"),
            _prop("align", "Căn ngang", "select", "left", _ALIGN_OPTS),
            _prop("warn", "Ngưỡng cảnh báo", "number", 0),
            _prop("hot", "Ngưỡng nóng", "number", 0),
            _prop("warn_color", "Màu cảnh báo", "color", "#ffb826"),
            _prop("hot_color", "Màu nóng", "color", "#ff2a5c"),
            _prop("invert_threshold", "Đảo ngưỡng (thấp là xấu)", "bool", False),
            _prop("prism", "Lăng kính Astral", "bool", False),
            _prop("glow", "Phát sáng (px)", "number", 0),
        ],
    },
    {
        "type": "gauge",
        "label": "Đồng hồ vòng",
        "default_size": [240, 240],
        "props": [
            _prop("source", "Nguồn", "source", "cpu_temp"),
            _prop("label", "Nhãn", "text", ""),
            _prop("show_label", "Hiện nhãn", "bool", True),
            _prop("show_value", "Hiện số", "bool", True),
            _prop("min", "Nhỏ nhất", "number", 0),
            _prop("max", "Lớn nhất", "number", 100),
            _prop("thickness", "Độ dày", "number", 18),
            _prop("style", "Kiểu vòng", "select", "arc", ["arc", "segments"]),
            _prop("segments", "Số đoạn", "number", 24),
            _prop("glow", "Phát sáng (px)", "number", 0),
            _prop("prism", "Lăng kính Astral", "bool", False),
            _prop("color", "Màu", "color", "#00e5ff"),
            _prop("track", "Màu nền vòng", "color", "#1c222f"),
            _prop("warn", "Ngưỡng cảnh báo", "number", 0),
            _prop("hot", "Ngưỡng nóng", "number", 0),
            _prop("warn_color", "Màu cảnh báo", "color", "#ffb826"),
            _prop("hot_color", "Màu nóng", "color", "#ff2a5c"),
            _prop("invert_threshold", "Đảo ngưỡng (thấp là xấu)", "bool", False),
            _prop("decimals", "Số lẻ", "number", 0),
            _prop("unit", "Đơn vị (ghi đè)", "text", ""),
            _prop("value_size", "Cỡ số (0 = tự)", "number", 0),
            _prop("font", "Phông", "font", DEFAULT_NUM_FONT, FONT_IDS),
            _prop("label_font", "Phông nhãn", "font", DEFAULT_FONT, FONT_IDS),
            _prop("start_angle", "Góc bắt đầu", "number", 135),
            _prop("end_angle", "Góc kết thúc", "number", 405),
        ],
    },
    {
        "type": "bar",
        "label": "Thanh",
        "default_size": [320, 60],
        "props": [
            _prop("source", "Nguồn", "source", "cpu_load"),
            _prop("label", "Nhãn", "text", ""),
            _prop("show_label", "Hiện nhãn", "bool", True),
            _prop("show_value", "Hiện số", "bool", True),
            _prop("min", "Nhỏ nhất", "number", 0),
            _prop("max", "Lớn nhất", "number", 100),
            _prop("direction", "Hướng", "select", "horizontal", ["horizontal", "vertical"]),
            _prop("style", "Kiểu thanh", "select", "solid", ["solid", "segments"]),
            _prop("segments", "Số đoạn", "number", 16),
            _prop("skew", "Xô ngang (px)", "number", 0),
            _prop("prism", "Lăng kính Astral", "bool", False),
            _prop("thickness", "Độ dày (0 = tự)", "number", 0),
            _prop("color", "Màu", "color", "#00e5ff"),
            _prop("track", "Màu nền", "color", "#1c222f"),
            _prop("radius", "Bo góc", "number", 8),
            _prop("warn", "Ngưỡng cảnh báo", "number", 0),
            _prop("hot", "Ngưỡng nóng", "number", 0),
            _prop("warn_color", "Màu cảnh báo", "color", "#ffb826"),
            _prop("hot_color", "Màu nóng", "color", "#ff2a5c"),
            _prop("invert_threshold", "Đảo ngưỡng (thấp là xấu)", "bool", False),
            _prop("decimals", "Số lẻ", "number", 0),
            _prop("unit", "Đơn vị (ghi đè)", "text", ""),
            _prop("label_size", "Cỡ nhãn", "number", 14),
            _prop("value_size", "Cỡ số", "number", 20),
            _prop("font", "Phông số", "font", DEFAULT_NUM_FONT, FONT_IDS),
            _prop("label_font", "Phông nhãn", "font", DEFAULT_FONT, FONT_IDS),
        ],
    },
    {
        "type": "graph",
        "label": "Biểu đồ",
        "default_size": [400, 180],
        "props": [
            _prop("source", "Nguồn", "source", "cpu_temp"),
            _prop("label", "Nhãn", "text", ""),
            _prop("show_label", "Hiện nhãn", "bool", True),
            _prop("show_value", "Hiện số", "bool", True),
            _prop("auto_range", "Tự co trục", "bool", True),
            _prop("min", "Nhỏ nhất", "number", 0),
            _prop("max", "Lớn nhất", "number", 100),
            _prop("seconds", "Số giây", "number", 60),
            _prop("color", "Màu đường", "color", "#00e5ff"),
            _prop("fill", "Tô dưới đường", "bool", True),
            _prop("fill_alpha", "Độ đục phần tô", "number", 60),
            _prop("line_width", "Độ dày đường", "number", 3),
            _prop("glow", "Phát sáng", "number", 0),
            _prop("grid", "Lưới", "bool", True),
            _prop("decimals", "Số lẻ", "number", 1),
            _prop("unit", "Đơn vị (ghi đè)", "text", ""),
            _prop("label_size", "Cỡ nhãn", "number", 14),
            _prop("value_size", "Cỡ số", "number", 18),
            _prop("font", "Phông số", "font", DEFAULT_NUM_FONT, FONT_IDS),
            _prop("label_font", "Phông nhãn", "font", DEFAULT_FONT, FONT_IDS),
        ],
    },
    {
        "type": "clock",
        "label": "Đồng hồ",
        "default_size": [300, 100],
        "props": [
            _prop("format", "Định dạng giờ", "text", "%H:%M"),
            _prop("label", "Nhãn", "text", ""),
            _prop("show_label", "Hiện nhãn", "bool", False),
            _prop("size", "Cỡ chữ", "number", 64),
            _prop("label_size", "Cỡ nhãn", "number", 14),
            _prop("color", "Màu", "color", "#f4f7fc"),
            _prop("label_color", "Màu nhãn", "color", "#8491a6"),
            _prop("font", "Phông", "font", DEFAULT_NUM_FONT, FONT_IDS),
            _prop("label_font", "Phông nhãn", "font", DEFAULT_FONT, FONT_IDS),
            _prop("align", "Căn ngang", "select", "left", _ALIGN_OPTS),
            _prop("valign", "Căn dọc", "select", "middle", _VALIGN_OPTS),
        ],
    },
    {
        "type": "image",
        "label": "Ảnh / GIF",
        "default_size": [240, 160],
        "props": [
            _prop("path", "Tệp ảnh/GIF", "file", ""),
            _prop("fit", "Khớp khung", "select", "contain", _FIT_OPTS),
            _prop("opacity", "Độ đục (%)", "number", 100),
            _prop("radius", "Bo góc", "number", 0),
        ],
    },
    {
        "type": "rect",
        "label": "Khối / kính",
        "default_size": [300, 150],
        "props": [
            _prop("fill", "Màu nền", "color", "#0b0e15"),
            _prop("fill2", "Màu nền 2", "color", ""),
            _prop("gradient", "Chuyển sắc", "select", "none", ["none", "horizontal", "vertical", "diagonal"]),
            _prop("alpha", "Độ đục nền (0-255)", "number", 180),
            _prop("radius", "Bo góc", "number", 16),
            _prop("chamfer", "Vát góc", "number", 0),
            _prop("chamfer_corners", "Góc vát", "select", "all", ["all", "tl_br", "tr_bl", "tr", "bl"]),
            _prop("skew", "Xô ngang (px)", "number", 0),
            _prop("outline", "Màu viền", "color", "#3e495e"),
            _prop("border_width", "Dày viền", "number", 1),
            _prop("glow", "Phát sáng viền (px)", "number", 0),
            _prop("pattern", "Hoạ tiết", "select", "none", ["none", "stripes", "hex", "grid", "brushed"]),
            _prop("pattern_color", "Màu hoạ tiết", "color", "#ffffff"),
            _prop("pattern_alpha", "Độ đục hoạ tiết (0-255)", "number", 18),
            _prop("pattern_spacing", "Khoảng cách hoạ tiết", "number", 14),
            _prop("accent_line", "Vạch nhấn", "select", "none", ["none", "top", "bottom", "left"]),
            _prop("accent_color", "Màu vạch nhấn", "color", "#ff0a2b"),
            _prop("blur", "Làm mờ nền phía sau", "number", 0),
        ],
    },
]

_WIDGET_BY_TYPE = {w["type"]: w for w in WIDGET_TYPES}
_WIDGET_DEFAULTS: dict[str, dict[str, Any]] = {
    w["type"]: {p["key"]: copy.deepcopy(p.get("default")) for p in w["props"]} for w in WIDGET_TYPES
}


def widget_types() -> list[dict[str, Any]]:
    return copy.deepcopy(WIDGET_TYPES)


# ---------------------------------------------------------------- bo cuc/mau --
def _widget(wid, wtype, x, y, w, h, props, z=0):
    return {
        "id": wid,
        "type": wtype,
        "x": int(x),
        "y": int(y),
        "w": int(w),
        "h": int(h),
        "z": int(z),
        "props": dict(props),
    }


def _normalize_background(bg: Any) -> dict[str, Any]:
    bg = bg if isinstance(bg, dict) else {}
    btype = str(bg.get("type") or "color").strip().lower()
    if btype not in BACKGROUND_TYPES:
        btype = "color"
    fit = str(bg.get("fit") or "cover").strip().lower()
    if fit not in FIT_VALUES:
        fit = "cover"
    value = bg.get("value")
    if value is None:
        value = "#05070c" if btype == "color" else (DEFAULT_VIDEO_NAME if btype == "video" else "")
    value = str(value)
    if btype == "color" and not value.strip():
        value = "#05070c"
    if btype == "video" and not value.strip():
        value = DEFAULT_VIDEO_NAME
    return {"type": btype, "value": value, "fit": fit}


def _normalize_widget(w: dict[str, Any], fallback_id: str) -> dict[str, Any] | None:
    if not isinstance(w, dict):
        return None
    wtype = str(w.get("type") or "")
    if wtype not in _WIDGET_BY_TYPE:
        return None
    props = copy.deepcopy(_WIDGET_DEFAULTS.get(wtype, {}))
    raw_props = w.get("props")
    if isinstance(raw_props, dict):
        props.update(raw_props)
    try:
        x = int(w.get("x", 0))
        y = int(w.get("y", 0))
        ww = max(1, int(w.get("w", _WIDGET_BY_TYPE[wtype]["default_size"][0])))
        hh = max(1, int(w.get("h", _WIDGET_BY_TYPE[wtype]["default_size"][1])))
        z = int(w.get("z", 0))
    except (TypeError, ValueError):
        return None
    return {
        "id": str(w.get("id") or fallback_id),
        "type": wtype,
        "x": x,
        "y": y,
        "w": ww,
        "h": hh,
        "z": z,
        "props": props,
    }


def normalize_layout(layout_id: str, layout: Any) -> dict[str, Any]:
    layout = layout if isinstance(layout, dict) else {}
    orient = str(layout.get("orient") or "landscape").strip().lower()
    if orient not in CANVAS_SIZES:
        orient = "landscape"
    widgets = []
    for i, w in enumerate(layout.get("widgets") or []):
        nw = _normalize_widget(w, f"w{i + 1}")
        if nw is not None:
            widgets.append(nw)
    out: dict[str, Any] = {
        "name": str(layout.get("name") or layout_id or "Bố cục"),
        "orient": orient,
        "background": _normalize_background(layout.get("background")),
        "widgets": widgets,
    }
    if layout.get("template"):
        out["template"] = str(layout["template"])
    if "rev" in layout and layout.get("rev") is not None:
        try:
            out["rev"] = int(layout["rev"])
        except (TypeError, ValueError):
            pass
    if layout.get("edited"):
        out["edited"] = True
    return out


def _blank_layout(name="Bố cục mới", orient="landscape") -> dict[str, Any]:
    return {
        "name": name,
        "orient": orient,
        "background": {"type": "color", "value": "#05070c", "fit": "cover"},
        "widgets": [],
    }


TEMPLATE_REV = 4
LEGACY_TEMPLATE_IDS = ("goc", "tongquan", "game", "doc")

_QUOTA_THRESH = {
    "color": "#3fb950",
    "warn": 50,
    "hot": 20,
    "warn_color": "#ffb826",
    "hot_color": "#ff2a5c",
    "invert_threshold": True,
}

# 5 nguon AI theo thu tu co dinh: (khoa pool, nhan hien thi, mau nhan rieng)
_QUOTA_MODELS = (
    ("claude", "Claude", "#f08a5d"),
    ("chatgpt", "GPT Plus", "#22c55e"),
    ("chatgptbiz", "GPT Biz", "#2dd4bf"),
    ("gemini", "Gemini", "#60a5fa"),
    ("opencode", "DeepSeek", "#a78bfa"),
)


def _qbar(
    wid,
    x,
    y,
    w,
    h,
    src,
    label,
    *,
    label_size=16,
    value_size=20,
    thickness=12,
    track="#1c222f",
    z=1,
    style="solid",
    segments=16,
    skew=0,
    radius=6,
    label_font=DEFAULT_FONT,
    label_color="#8491a6",
    color=None,
):
    props = {
        "source": src,
        "label": label,
        "decimals": 0,
        "label_size": label_size,
        "value_size": value_size,
        "thickness": thickness,
        "track": track,
        "radius": radius,
        "style": style,
        "segments": segments,
        "skew": skew,
        "label_font": label_font,
        "label_color": label_color,
    }
    props.update(_QUOTA_THRESH)
    if color:
        props["color"] = color
    return _widget(wid, "bar", x, y, w, h, props, z)


def _quota_block(
    x: int,
    y: int,
    w: int,
    h: int,
    *,
    bg_id: str | None = "quota_bg",
    rect_props: dict[str, Any] | None = None,
    title: str = "AI QUOTA",
    title_color: str = "#8491a6",
    col_hdr_color: str = "#94a3b8",
    title_font: str = DEFAULT_NUM_FONT,
    label_font: str = "BeVietnamPro-SemiBold",
    num_font: str = DEFAULT_NUM_FONT,
    track: str = "#1c222f",
    bar_style: str = "solid",
    skew: int = 0,
    radius: int = 5,
    letter_spacing: int = 0,
    z: int = 1,
) -> list[dict[str, Any]]:
    """Dung khoi AI quota 5 nguon x (5h + tuan) gon trong hinh chu nhat (x, y, w, h)."""
    ws: list[dict[str, Any]] = []
    if bg_id is not None:
        ws.append(_widget(bg_id, "rect", x, y, w, h, dict(rect_props or {}), max(0, z - 1)))

    px = 16 if w >= 520 else (12 if w >= 420 else 10)
    py = 6 if h < 172 else (8 if h < 192 else (10 if h < 220 else 12))
    ix, iw = x + px, max(1, w - 2 * px)
    iy, ih = y + py, max(1, h - 2 * py)

    hdr_h = 20 if ih < 156 else (22 if ih < 185 else 24)
    hdr_gap = 4 if ih < 165 else (6 if ih < 200 else 8)
    rows_top = iy + hdr_h + hdr_gap
    rows_h = max(100, ih - hdr_h - hdr_gap)
    row_gap = 2 if rows_h < 130 else (4 if rows_h < 165 else (6 if rows_h < 205 else 8))
    row_h = max(20, (rows_h - 4 * row_gap) // 5)
    used_h = 5 * row_h + 4 * row_gap
    rows_y = rows_top + max(0, (rows_h - used_h) // 2)

    if w >= 640 and row_h >= 27:
        text_sz, val_sz, hdr_sz = 18, 18, 16
        lbl_w, val_w, lbl_gap, val_gap, mid_gap = 104, 58, 12, 8, 22
    elif w >= 500 and row_h >= 25:
        text_sz, val_sz, hdr_sz = 17, 17, 16
        lbl_w, val_w, lbl_gap, val_gap, mid_gap = 96, 54, 10, 8, 16
    else:
        text_sz, val_sz, hdr_sz = 16, 16, 16
        lbl_w, val_w, lbl_gap, val_gap, mid_gap = 88, 50, 8, 6, 12

    avail = max(120, iw - lbl_w - lbl_gap - mid_gap)
    col_w = avail // 2
    bar_w = max(24, col_w - val_gap - val_w)
    col5_x = ix + lbl_w + lbl_gap
    val5_x = col5_x + bar_w + val_gap
    colw_x = ix + iw - col_w
    valw_x = colw_x + bar_w + val_gap

    bar_thick = max(8, min(14, row_h // 2))
    seg_n = max(8, min(20, bar_w // 14))
    bar_skew = skew if bar_w >= 80 else min(skew, 4)

    hdr_ls = letter_spacing if letter_spacing else 1
    ws.append(
        _widget(
            "q_hdr",
            "text",
            ix,
            iy,
            lbl_w,
            hdr_h,
            {
                "text": title,
                "size": hdr_sz,
                "font": title_font,
                "color": title_color,
                "align": "left",
                "valign": "middle",
                "letter_spacing": hdr_ls,
            },
            z,
        )
    )
    ws.append(
        _widget(
            "q_h5",
            "text",
            col5_x,
            iy,
            col_w,
            hdr_h,
            {
                "text": "5H",
                "size": hdr_sz,
                "font": title_font,
                "color": col_hdr_color,
                "align": "center",
                "valign": "middle",
                "letter_spacing": hdr_ls,
            },
            z,
        )
    )
    ws.append(
        _widget(
            "q_hw",
            "text",
            colw_x,
            iy,
            col_w,
            hdr_h,
            {
                "text": "TUẦN",
                "size": hdr_sz,
                "font": title_font,
                "color": col_hdr_color,
                "align": "center",
                "valign": "middle",
                "letter_spacing": hdr_ls,
            },
            z,
        )
    )

    for idx, (pid, pname, accent) in enumerate(_QUOTA_MODELS):
        ry = rows_y + idx * (row_h + row_gap)
        ws.append(
            _widget(
                f"q_{pid}_lbl",
                "text",
                ix,
                ry,
                lbl_w,
                row_h,
                {
                    "text": pname,
                    "size": text_sz,
                    "font": label_font,
                    "color": accent,
                    "align": "left",
                    "valign": "middle",
                },
                z,
            )
        )
        for suffix, bx, vx in (("5h", col5_x, val5_x), ("tuan", colw_x, valw_x)):
            src = f"quota_{pid}_{suffix}"
            bprops = {
                "source": src,
                "label": "",
                "show_label": False,
                "show_value": False,
                "decimals": 0,
                "thickness": bar_thick,
                "track": track,
                "radius": radius,
                "style": bar_style,
                "segments": seg_n,
                "skew": bar_skew,
                **_QUOTA_THRESH,
                "color": accent,
            }
            vprops = {
                "source": src,
                "label": "",
                "show_label": False,
                "decimals": 0,
                "size": val_sz,
                "font": num_font,
                "align": "right",
                **_QUOTA_THRESH,
                "color": accent,
            }
            ws.append(_widget(f"q_{pid}_{suffix}_b", "bar", bx, ry, bar_w, row_h, bprops, z))
            ws.append(_widget(f"q_{pid}_{suffix}_v", "value", vx, ry, val_w, row_h, vprops, z))
    return ws


def _quota_weekly_block(
    x: int,
    y: int,
    w: int,
    h: int,
    *,
    bg_id: str | None = "q_bg",
    rect_props: dict[str, Any] | None = None,
    title: str = "AI QUOTA · TUẦN",
    title_color: str = "#8b9bb4",
    track: str = "#1c222f",
    show_bar: bool = True,
    z: int = 1,
) -> list[dict[str, Any]]:
    """Dai 5 nguon gon chi hien so tuan (dung cho theme toi gian va nang cap in-place)."""
    ws: list[dict[str, Any]] = []
    if bg_id is not None:
        ws.append(_widget(bg_id, "rect", x, y, w, h, dict(rect_props or {}), max(0, z - 1)))

    # Dai ngang 5 cot (vd toigian rev 4: 1184x144)
    if w >= 700 and h <= 180:
        px, py = 24, 14
        ix, iw = x + px, w - 2 * px
        iy = y + py
        hdr_h = 24
        ws.append(
            _widget(
                "q_hdr",
                "text",
                ix,
                iy,
                320,
                hdr_h,
                {"text": title, "size": 16, "font": DEFAULT_NUM_FONT, "color": title_color, "align": "left"},
                z,
            )
        )
        gap = 24
        col_w = (iw - 4 * gap) // 5
        by = iy + hdr_h + 12
        bh = max(56, h - py - (by - y))
        for idx, (pid, pname, accent) in enumerate(_QUOTA_MODELS):
            cx = ix + idx * (col_w + gap)
            ws.append(
                _qbar(
                    f"q_{pid}_tuan",
                    cx,
                    by,
                    col_w,
                    bh,
                    f"quota_{pid}_tuan",
                    pname,
                    label_size=16,
                    value_size=26,
                    thickness=10,
                    track=track,
                    radius=5,
                    label_font="BeVietnamPro-SemiBold",
                    label_color=accent,
                    color=accent,
                    z=z,
                )
            )
        return ws

    # Danh sach 5 hang doc (vd doc_toigian rev 4 hoac o nho in-place rev 3)
    if bg_id is None:
        px, py = 0, 0
    else:
        px = 24 if w >= 500 else 12
        py = 18 if h >= 240 else 8
    ix, iw = x + px, max(1, w - 2 * px)
    iy, ih = y + py, max(1, h - 2 * py)

    show_hdr = h >= 210
    if show_hdr:
        hdr_h = 24
        ws.append(
            _widget(
                "q_hdr",
                "text",
                ix,
                iy,
                min(iw, 320),
                hdr_h,
                {"text": title, "size": 16, "font": DEFAULT_NUM_FONT, "color": title_color, "align": "left"},
                z,
            )
        )
        rows_top = iy + hdr_h + 14
        rows_h = max(100, ih - hdr_h - 14)
    else:
        rows_top = iy
        rows_h = ih

    row_gap = 10 if rows_h >= 240 else (4 if rows_h >= 140 else 3)
    row_h = max(20, (rows_h - 4 * row_gap) // 5)
    used_h = 5 * row_h + 4 * row_gap
    rows_y = rows_top + max(0, (rows_h - used_h) // 2)

    if w >= 500:
        text_sz, val_sz, lbl_w, val_w, gap = 20, 22, 118, 68, 14
    else:
        text_sz, val_sz, lbl_w, val_w, gap = 16, 16, 88, 50, 8

    bar_w = iw - lbl_w - val_w - 2 * gap if show_bar else 0
    use_bar = show_bar and bar_w >= 48
    bar_thick = max(8, min(14, row_h // 3))

    for idx, (pid, pname, accent) in enumerate(_QUOTA_MODELS):
        ry = rows_y + idx * (row_h + row_gap)
        src = f"quota_{pid}_tuan"
        ws.append(
            _widget(
                f"q_{pid}_lbl",
                "text",
                ix,
                ry,
                lbl_w,
                row_h,
                {
                    "text": pname,
                    "size": text_sz,
                    "font": "BeVietnamPro-SemiBold",
                    "color": accent,
                    "align": "left",
                    "valign": "middle",
                },
                z,
            )
        )
        if use_bar:
            bx = ix + lbl_w + gap
            ws.append(
                _widget(
                    f"q_{pid}_tuan_b",
                    "bar",
                    bx,
                    ry,
                    bar_w,
                    row_h,
                    {
                        "source": src,
                        "label": "",
                        "show_label": False,
                        "show_value": False,
                        "decimals": 0,
                        "thickness": bar_thick,
                        "track": track,
                        "radius": 5,
                        **_QUOTA_THRESH,
                        "color": accent,
                    },
                    z,
                )
            )
        vx = ix + iw - val_w
        ws.append(
            _widget(
                f"q_{pid}_tuan_v",
                "value",
                vx,
                ry,
                val_w,
                row_h,
                {
                    "source": src,
                    "label": "",
                    "show_label": False,
                    "decimals": 0,
                    "size": val_sz,
                    "font": DEFAULT_NUM_FONT,
                    "align": "right",
                    **_QUOTA_THRESH,
                    "color": accent,
                },
                z,
            )
        )
    return ws


def _ai_quota_cards(x: int, y: int, w: int, h: int, *, z: int = 1) -> list[dict[str, Any]]:
    """5 the lon can doi cho man rieng ai_quota (DeepSeek co them thang)."""
    ws: list[dict[str, Any]] = []
    gap = 12
    card_w = (w - 4 * gap) // 5
    inner_x = 16
    inner_w = card_w - 2 * inner_x
    g_sz = min(176, inner_w - 16)
    gx_off = (card_w - g_sz) // 2

    for idx, (pid, pname, accent) in enumerate(_QUOTA_MODELS):
        cx = x + idx * (card_w + gap)
        ws.append(
            _widget(
                f"{pid}_bg",
                "rect",
                cx,
                y,
                card_w,
                h,
                {
                    "fill": "#101726",
                    "alpha": 235,
                    "radius": 16,
                    "outline": "#2a3b58",
                    "border_width": 1,
                    "accent_line": "top",
                    "accent_color": accent,
                },
                max(0, z - 1),
            )
        )
        ws.append(
            _widget(
                f"{pid}_hdr",
                "text",
                cx + 12,
                y + 18,
                card_w - 24,
                34,
                {
                    "text": pname.upper(),
                    "size": 22,
                    "font": DEFAULT_NUM_FONT,
                    "color": accent,
                    "align": "center",
                    "letter_spacing": 1,
                },
                z,
            )
        )
        ws.append(
            _widget(
                f"{pid}_g5",
                "gauge",
                cx + gx_off,
                y + 64,
                g_sz,
                g_sz,
                {
                    "source": f"quota_{pid}_5h",
                    "label": "",
                    "show_label": False,
                    "show_value": True,
                    "value_size": 40,
                    "min": 0,
                    "max": 100,
                    "thickness": 18,
                    "decimals": 0,
                    "track": "#1b2638",
                    **_QUOTA_THRESH,
                    "color": accent,
                },
                z,
            )
        )
        ws.append(
            _widget(
                f"{pid}_g5_lbl",
                "text",
                cx + inner_x,
                y + 64 + g_sz + 4,
                inner_w,
                24,
                {
                    "text": "CỬA SỔ 5H",
                    "size": 16,
                    "font": "ChakraPetch-SemiBold",
                    "color": "#8491a6",
                    "align": "center",
                },
                z,
            )
        )
        bar_y0 = y + 64 + g_sz + 40
        ws.append(
            _qbar(
                f"{pid}_b5",
                cx + inner_x,
                bar_y0,
                inner_w,
                84,
                f"quota_{pid}_5h",
                "5H",
                label_size=16,
                value_size=24,
                thickness=14,
                track="#1b2638",
                label_font="ChakraPetch-SemiBold",
                label_color="#94a3b8",
                color=accent,
                z=z,
            )
        )
        ws.append(
            _qbar(
                f"{pid}_bt",
                cx + inner_x,
                bar_y0 + 100,
                inner_w,
                84,
                f"quota_{pid}_tuan",
                "TUẦN",
                label_size=16,
                value_size=24,
                thickness=14,
                track="#1b2638",
                label_font="ChakraPetch-SemiBold",
                label_color="#94a3b8",
                color=accent,
                z=z,
            )
        )
        if pid == "opencode":
            ws.append(
                _qbar(
                    f"{pid}_bm",
                    cx + inner_x,
                    bar_y0 + 200,
                    inner_w,
                    84,
                    "quota_opencode_thang",
                    "THÁNG",
                    label_size=16,
                    value_size=24,
                    thickness=14,
                    track="#1b2638",
                    label_font="ChakraPetch-SemiBold",
                    label_color="#94a3b8",
                    color=accent,
                    z=z,
                )
            )
        else:
            ws.append(
                _widget(
                    f"{pid}_vt",
                    "value",
                    cx + inner_x,
                    bar_y0 + 196,
                    inner_w,
                    96,
                    {
                        "source": f"quota_{pid}_tuan",
                        "label": "TUẦN CÒN LẠI",
                        "size": 46,
                        "label_size": 16,
                        "decimals": 0,
                        "align": "center",
                        "label_color": "#8491a6",
                        **_QUOTA_THRESH,
                        "color": accent,
                    },
                    z,
                )
            )
    return ws


# Kieu khoi quota dung chung cho 13 theme 5 nguon x (5h + tuan) va nang cap rev 3 -> 4.
_QUOTA_STYLES: dict[str, dict[str, Any]] = {
    "goc": {
        "bg_id": "quota_bg",
        "rect_props": {"fill": "#0b0e15", "alpha": 212, "radius": 14},
        "title_color": "#8491a6",
        "col_hdr_color": "#94a3b8",
        "track": "#1c222f",
    },
    "tongquan": {
        "bg_id": "quota_bg",
        "rect_props": {"fill": "#0b0e15", "alpha": 190, "radius": 12},
        "title_color": "#8491a6",
        "col_hdr_color": "#94a3b8",
        "track": "#1c222f",
    },
    "game": {
        "bg_id": "quota_bg",
        "rect_props": {"fill": "#0b0e15", "alpha": 190, "radius": 12},
        "title_color": "#8491a6",
        "col_hdr_color": "#94a3b8",
        "track": "#1c222f",
    },
    "doc": {
        "bg_id": "quota_bg",
        "rect_props": {"fill": "#0b0e15", "alpha": 190, "radius": 12},
        "title_color": "#8491a6",
        "col_hdr_color": "#94a3b8",
        "track": "#1c222f",
    },
    "rog": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#120a0e",
            "alpha": 228,
            "chamfer": 14,
            "chamfer_corners": "tr_bl",
            "outline": "#ff0a2b",
            "border_width": 1,
            "accent_line": "bottom",
            "accent_color": "#ff0a2b",
        },
        "title_color": "#ff3b52",
        "col_hdr_color": "#c4b0b6",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#28141a",
        "bar_style": "segments",
        "skew": 6,
        "letter_spacing": 1,
    },
    "rog_strix": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#120a0e",
            "alpha": 228,
            "chamfer": 14,
            "chamfer_corners": "tr_bl",
            "outline": "#ff0a2b",
            "border_width": 1,
            "accent_line": "left",
            "accent_color": "#ff0a2b",
        },
        "title_color": "#ff3b52",
        "col_hdr_color": "#c4b0b6",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#28141a",
        "bar_style": "segments",
        "skew": 6,
        "letter_spacing": 1,
    },
    "rog_strix_doc": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#120a0e",
            "alpha": 228,
            "chamfer": 16,
            "chamfer_corners": "tr_bl",
            "outline": "#ff0a2b",
            "border_width": 1,
            "accent_line": "bottom",
            "accent_color": "#ff0a2b",
        },
        "title_color": "#ff3b52",
        "col_hdr_color": "#c4b0b6",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#28141a",
        "bar_style": "segments",
        "skew": 6,
        "letter_spacing": 1,
    },
    "rog_glacial": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#0d1926",
            "alpha": 218,
            "chamfer": 14,
            "chamfer_corners": "tr_bl",
            "outline": "#62cefa",
            "border_width": 1,
            "accent_line": "left",
            "accent_color": "#e30019",
        },
        "title_color": "#62cefa",
        "col_hdr_color": "#9fd3ee",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#162d40",
        "bar_style": "segments",
        "radius": 2,
        "letter_spacing": 1,
    },
    "rog_glacial_doc": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#0d1926",
            "alpha": 220,
            "chamfer": 16,
            "chamfer_corners": "tr_bl",
            "outline": "#62cefa",
            "border_width": 1,
            "accent_line": "bottom",
            "accent_color": "#3fb6e8",
        },
        "title_color": "#62cefa",
        "col_hdr_color": "#9fd3ee",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#162d40",
        "bar_style": "segments",
        "radius": 2,
        "letter_spacing": 1,
    },
    "rog_astral": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#13151c",
            "alpha": 228,
            "chamfer": 10,
            "chamfer_corners": "tr_bl",
            "outline": "#8b94ab",
            "border_width": 1,
            "pattern": "brushed",
            "pattern_color": "#e2e8f6",
            "pattern_alpha": 10,
            "pattern_spacing": 12,
            "accent_line": "bottom",
            "accent_color": "prism",
        },
        "title_color": "#e2e8f6",
        "col_hdr_color": "#a8b0c4",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#222532",
        "bar_style": "segments",
        "skew": 6,
        "letter_spacing": 1,
    },
    "rog_astral_doc": {
        "bg_id": "quota_bg",
        "rect_props": {
            "fill": "#13151c",
            "alpha": 228,
            "chamfer": 12,
            "chamfer_corners": "tr_bl",
            "outline": "#8b94ab",
            "border_width": 1,
            "pattern": "brushed",
            "pattern_color": "#e2e8f6",
            "pattern_alpha": 10,
            "pattern_spacing": 12,
            "accent_line": "bottom",
            "accent_color": "prism",
        },
        "title_color": "#e2e8f6",
        "col_hdr_color": "#a8b0c4",
        "title_font": "ChakraPetch-Bold",
        "label_font": "ChakraPetch-SemiBold",
        "num_font": "ChakraPetch-Bold",
        "track": "#222532",
        "bar_style": "segments",
        "skew": 6,
        "letter_spacing": 1,
    },
    "cyberpunk": {
        "bg_id": "b3_bg",
        "rect_props": {
            "fill": "#0e0c24",
            "alpha": 235,
            "radius": 12,
            "outline": "#fcee0a",
            "border_width": 2,
        },
        "title_color": "#fcee0a",
        "col_hdr_color": "#00f5ff",
        "track": "#1a1830",
        "radius": 4,
    },
    "doc_tongquan2": {
        "bg_id": "q_bg",
        "rect_props": {
            "fill": "#0d1322",
            "alpha": 235,
            "radius": 16,
            "outline": "#253452",
            "border_width": 1,
        },
        "title_color": "#94a3b8",
        "col_hdr_color": "#cbd5e1",
        "track": "#172238",
    },
}


def _layout_templates() -> OrderedDict[str, dict[str, Any]]:
    """Cac mau co san (4 mau goc + 9 mau moi), dung dung nguon co tren may."""
    out: OrderedDict[str, dict[str, Any]] = OrderedDict()

    def _add(tid: str, raw: dict[str, Any]) -> None:
        raw = dict(raw)
        raw["template"] = tid
        raw["rev"] = TEMPLATE_REV
        out[tid] = normalize_layout(tid, raw)

    # 1) Turzx Screen goc: video nen bg_rog.h264 + lop phu RGBA.
    _add(
        "goc",
        {
            "name": "Turzx Screen gốc",
            "orient": "landscape",
            "background": {"type": "video", "value": DEFAULT_VIDEO_NAME, "fit": "cover"},
            "widgets": [
                # header
                _widget("hdr_bg", "rect", 424, 8, 432, 72, {"fill": "#0b0e15", "alpha": 205, "radius": 10}, 0),
                _widget("hdr_title", "text", 440, 16, 160, 56, {"text": "PARODA", "size": 24, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("hdr_clock", "clock", 608, 16, 232, 56, {"format": "%H:%M", "size": 46, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                # CPU
                _widget("cpu_bg", "rect", 16, 8, 392, 244, {"fill": "#0b0e15", "alpha": 212, "radius": 14}, 0),
                _widget("cpu_title", "text", 32, 16, 360, 24, {"text": "CPU · AMD Ryzen 9 9950X3D", "size": 17, "color": "#c6d0e0"}, 1),
                _widget("cpu_temp", "value", 32, 44, 208, 104, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 64, "label_size": 14, "decimals": 1, "warn": 80, "hot": 90}, 1),
                _widget("cpu_gauge", "gauge", 272, 44, 104, 96, {"source": "cpu_temp", "min": 0, "max": 100, "thickness": 12, "color": "#00e5ff", "warn": 80, "hot": 90, "decimals": 0, "show_label": False}, 1),
                _widget("cpu_power", "value", 248, 144, 144, 40, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 22, "label_size": 11, "decimals": 1, "align": "right"}, 1),
                _widget("cpu_load", "bar", 32, 192, 360, 48, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "color": "#00e5ff", "warn": 95, "thickness": 12}, 1),
                # RAM
                _widget("ram_bg", "rect", 16, 260, 392, 232, {"fill": "#0b0e15", "alpha": 212, "radius": 14}, 0),
                _widget("ram_title", "text", 32, 268, 360, 24, {"text": "RAM · 2 thanh DDR5", "size": 17, "color": "#c6d0e0"}, 1),
                _widget("ram_temp", "value", 32, 296, 200, 84, {"source": "ram_temp", "label": "NHIỆT ĐỘ", "size": 50, "label_size": 14, "decimals": 1, "warn": 55, "hot": 70}, 1),
                _widget("ram_used", "value", 248, 296, 144, 84, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 28, "label_size": 12, "decimals": 1, "align": "right", "color": "#f4f7fc"}, 1),
                _widget("ram_t1", "value", 32, 388, 160, 56, {"source": "ram_temp_1", "label": "Thanh 1", "size": 24, "label_size": 12, "decimals": 1, "warn": 55, "hot": 70, "label_color": "#8491a6"}, 1),
                _widget("ram_t2", "value", 208, 388, 184, 56, {"source": "ram_temp_2", "label": "Thanh 2", "size": 24, "label_size": 12, "decimals": 1, "warn": 55, "hot": 70, "label_color": "#8491a6", "align": "right"}, 1),
                _widget("ram_load", "bar", 32, 452, 360, 24, {"source": "ram_load", "label": "", "show_label": False, "show_value": False, "decimals": 0, "color": "#8b5cf6"}, 1),
                # GPU
                _widget("gpu_bg", "rect", 872, 8, 392, 244, {"fill": "#0b0e15", "alpha": 212, "radius": 14}, 0),
                _widget("gpu_title", "text", 888, 16, 360, 24, {"text": "GPU · ROG Astral RTX 5080", "size": 17, "color": "#c6d0e0"}, 1),
                _widget("gpu_temp", "value", 888, 44, 208, 104, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 64, "label_size": 14, "decimals": 1, "warn": 75, "hot": 83}, 1),
                _widget("gpu_gauge", "gauge", 1128, 44, 104, 96, {"source": "gpu_temp", "min": 0, "max": 100, "thickness": 12, "color": "#00e5ff", "warn": 75, "hot": 83, "decimals": 0, "show_label": False}, 1),
                _widget("gpu_power", "value", 1104, 144, 144, 40, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 22, "label_size": 11, "decimals": 1, "align": "right"}, 1),
                _widget("gpu_load", "bar", 888, 192, 168, 48, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 1, "color": "#00e5ff", "warn": 95, "thickness": 12}, 1),
                _widget("gpu_vram", "bar", 1080, 192, 168, 48, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "color": "#8b5cf6", "thickness": 12}, 1),
                # SSD
                _widget("ssd_bg", "rect", 872, 260, 392, 232, {"fill": "#0b0e15", "alpha": 212, "radius": 14}, 0),
                _widget("ssd_title", "text", 888, 268, 360, 24, {"text": "SSD", "size": 17, "color": "#c6d0e0"}, 1),
                _widget("ssd0", "value", 888, 300, 168, 76, {"source": "disk_0_temp", "label": "SSD 1", "size": 30, "label_size": 12, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd1", "value", 1080, 300, 168, 76, {"source": "disk_1_temp", "label": "SSD 2", "size": 30, "label_size": 12, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd2", "value", 888, 392, 168, 76, {"source": "disk_2_temp", "label": "SSD 3", "size": 30, "label_size": 12, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd3", "value", 1080, 392, 168, 76, {"source": "disk_3_temp", "label": "SSD 4", "size": 30, "label_size": 12, "decimals": 0, "warn": 60, "hot": 70}, 1),
                # nuoc
                _widget("water_bg", "rect", 424, 364, 432, 128, {"fill": "#0b0e15", "alpha": 212, "radius": 14}, 0),
                _widget("water_title", "text", 440, 372, 192, 24, {"text": "NƯỚC", "size": 16, "font": "ChakraPetch-Bold", "color": "#8491a6"}, 1),
                _widget("water_temp", "value", 440, 400, 192, 84, {"source": "water_temp", "label": "NHIỆT ĐỘ NƯỚC", "size": 50, "label_size": 12, "decimals": 1, "warn": 38, "hot": 42}, 1),
                _widget("pump", "value", 648, 376, 192, 52, {"source": "pump_rpm", "label": "BƠM", "size": 26, "label_size": 12, "decimals": 0, "align": "right"}, 1),
                _widget("flow", "value", 648, 436, 192, 48, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 22, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                # quota 5 nguon x (5h + tuan)
                *_quota_block(16, 504, 1248, 200, **_QUOTA_STYLES["goc"]),
            ],
        },
    )

    # 2) Tong quan he thong
    _add(
        "tongquan",
        {
            "name": "Tổng quan hệ thống",
            "orient": "landscape",
            "background": {"type": "color", "value": "#05070c", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 16, 16, 1248, 64, {"fill": "#0b0e15", "alpha": 200, "radius": 12}, 0),
                _widget("title", "text", 40, 24, 480, 48, {"text": "TỔNG QUAN HỆ THỐNG", "size": 28, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("fps", "value", 544, 24, 192, 48, {"source": "fps", "label": "FPS", "size": 34, "label_size": 12, "decimals": 0, "color": "#3fb950", "align": "center"}, 1),
                _widget("clock", "clock", 920, 24, 320, 48, {"format": "%H:%M:%S", "size": 38, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                _widget("cpu_gauge", "gauge", 36, 92, 240, 240, {"source": "cpu_temp", "label": "CPU", "min": 0, "max": 100, "thickness": 20, "color": "#00e5ff", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("gpu_gauge", "gauge", 320, 92, 240, 240, {"source": "gpu_temp", "label": "GPU", "min": 0, "max": 100, "thickness": 20, "color": "#00e5ff", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("ram_gauge", "gauge", 604, 92, 240, 240, {"source": "ram_load", "label": "RAM", "min": 0, "max": 100, "thickness": 20, "color": "#8b5cf6", "decimals": 0}, 1),
                _widget("side_bg", "rect", 888, 92, 376, 240, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("cpu_load", "value", 904, 100, 168, 52, {"source": "cpu_load", "label": "TẢI CPU", "size": 23, "label_size": 12, "decimals": 1}, 1),
                _widget("gpu_load", "value", 1080, 100, 168, 52, {"source": "gpu_load", "label": "TẢI GPU", "size": 23, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                _widget("cpu_power", "value", 904, 156, 168, 52, {"source": "cpu_power", "label": "CPU W", "size": 23, "label_size": 12, "decimals": 1}, 1),
                _widget("gpu_power", "value", 1080, 156, 168, 52, {"source": "gpu_power", "label": "GPU W", "size": 23, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                _widget("cpu_clock", "value", 904, 212, 168, 52, {"source": "cpu_clock", "label": "CPU MHz", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("gpu_clock", "value", 1080, 212, 168, 52, {"source": "gpu_clock", "label": "GPU MHz", "size": 22, "label_size": 12, "decimals": 0, "align": "right"}, 1),
                _widget("ram_temp", "value", 904, 268, 168, 52, {"source": "ram_temp", "label": "NHIỆT RAM", "size": 22, "label_size": 12, "decimals": 1, "warn": 55, "hot": 70}, 1),
                _widget("ram_used", "value", 1080, 268, 168, 52, {"source": "ram_used_gb", "label": "RAM DÙNG", "size": 22, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                _widget("water_bg", "rect", 16, 344, 312, 128, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("water_temp", "value", 32, 356, 136, 104, {"source": "water_temp", "label": "NƯỚC", "size": 40, "label_size": 12, "decimals": 1, "warn": 38, "hot": 42}, 1),
                _widget("pump", "value", 176, 356, 136, 48, {"source": "pump_rpm", "label": "BƠM", "size": 22, "label_size": 12, "decimals": 0, "align": "right"}, 1),
                _widget("flow", "value", 176, 412, 136, 48, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 20, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                _widget("fans_bg", "rect", 344, 344, 400, 128, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("fan0", "value", 360, 356, 88, 48, {"source": "fan_0", "label": "Fan 1", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan1", "value", 456, 356, 88, 48, {"source": "fan_1", "label": "Fan 2", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan2", "value", 552, 356, 88, 48, {"source": "fan_2", "label": "Fan 3", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan3", "value", 648, 356, 88, 48, {"source": "fan_3", "label": "Fan 4", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan4", "value", 360, 412, 88, 48, {"source": "fan_4", "label": "Fan 5", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan5", "value", 456, 412, 88, 48, {"source": "fan_5", "label": "Fan 6", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("fan6", "value", 552, 412, 88, 48, {"source": "fan_6", "label": "Fan 7", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("pump_pwm", "value", 648, 412, 88, 48, {"source": "pump_pwm", "label": "Bơm PWM", "size": 20, "label_size": 11, "decimals": 0}, 1),
                _widget("disk_bg", "rect", 760, 344, 504, 128, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("ssd0", "value", 776, 356, 112, 48, {"source": "disk_0_temp", "label": "SSD 1", "size": 22, "label_size": 11, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd1", "value", 896, 356, 112, 48, {"source": "disk_1_temp", "label": "SSD 2", "size": 22, "label_size": 11, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd2", "value", 1016, 356, 112, 48, {"source": "disk_2_temp", "label": "SSD 3", "size": 22, "label_size": 11, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("ssd3", "value", 1136, 356, 112, 48, {"source": "disk_3_temp", "label": "SSD 4", "size": 22, "label_size": 11, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("disk_read", "value", 776, 412, 224, 48, {"source": "disk_read", "label": "ĐỌC Ổ ĐĨA", "size": 20, "label_size": 11, "decimals": 1}, 1),
                _widget("disk_write", "value", 1016, 412, 232, 48, {"source": "disk_write", "label": "GHI Ổ ĐĨA", "size": 20, "label_size": 11, "decimals": 1, "align": "right"}, 1),
                _widget("graph_cpu", "graph", 16, 484, 336, 220, {"source": "cpu_temp", "label": "CPU 60s", "color": "#00e5ff", "seconds": 60, "decimals": 1, "unit": "°C"}, 1),
                _widget("graph_gpu", "graph", 368, 484, 336, 220, {"source": "gpu_temp", "label": "GPU 60s", "color": "#3fb950", "seconds": 60, "decimals": 1, "unit": "°C"}, 1),
                *_quota_block(720, 484, 544, 220, **_QUOTA_STYLES["tongquan"]),
            ],
        },
    )

    # 3) Game / FPS
    _add(
        "game",
        {
            "name": "Game / FPS",
            "orient": "landscape",
            "background": {"type": "color", "value": "#05070c", "fit": "cover"},
            "widgets": [
                _widget("title", "text", 32, 16, 424, 48, {"text": "GAME / FPS", "size": 30, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("clock", "clock", 920, 16, 328, 48, {"format": "%H:%M", "size": 38, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                _widget("fps", "value", 32, 72, 496, 192, {"source": "fps", "label": "FPS", "size": 146, "label_size": 22, "decimals": 0, "color": "#3fb950", "align": "left"}, 1),
                _widget("fps_graph", "graph", 32, 280, 496, 192, {"source": "fps", "label": "FPS 60s", "auto_range": False, "min": 0, "max": 240, "seconds": 60, "color": "#3fb950", "decimals": 0}, 1),
                _widget("gpu_bg", "rect", 552, 80, 344, 392, {"fill": "#0b0e15", "alpha": 190, "radius": 14}, 0),
                _widget("gpu_temp", "value", 576, 92, 296, 124, {"source": "gpu_temp", "label": "GPU", "size": 84, "label_size": 16, "decimals": 1, "warn": 75, "hot": 83}, 1),
                _widget("gpu_load", "bar", 576, 224, 296, 56, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 1, "color": "#00e5ff", "warn": 95, "thickness": 14}, 1),
                _widget("gpu_vram", "bar", 576, 288, 296, 56, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "color": "#8b5cf6", "thickness": 14}, 1),
                _widget("gpu_power", "value", 576, 356, 144, 88, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 28, "label_size": 12, "decimals": 1}, 1),
                _widget("gpu_clock", "value", 728, 356, 144, 88, {"source": "gpu_clock", "label": "XUNG NHỊP", "size": 22, "label_size": 12, "decimals": 0, "align": "right"}, 1),
                _widget("cpu_bg", "rect", 920, 80, 328, 392, {"fill": "#0b0e15", "alpha": 190, "radius": 14}, 0),
                _widget("cpu_temp", "value", 944, 92, 280, 124, {"source": "cpu_temp", "label": "CPU", "size": 84, "label_size": 16, "decimals": 1, "warn": 80, "hot": 90}, 1),
                _widget("cpu_load", "bar", 944, 224, 280, 56, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "color": "#00e5ff", "warn": 95, "thickness": 14}, 1),
                _widget("cpu_power", "value", 944, 288, 136, 78, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 26, "label_size": 12, "decimals": 1}, 1),
                _widget("cpu_clock", "value", 1088, 288, 136, 78, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 20, "label_size": 12, "decimals": 0, "align": "right"}, 1),
                _widget("ram_load", "value", 944, 374, 136, 78, {"source": "ram_load", "label": "RAM", "size": 26, "label_size": 12, "decimals": 1}, 1),
                _widget("ram_temp", "value", 1088, 374, 136, 78, {"source": "ram_temp", "label": "NHIỆT RAM", "size": 26, "label_size": 12, "decimals": 1, "warn": 55, "hot": 70, "align": "right"}, 1),
                *_quota_block(32, 484, 552, 220, **_QUOTA_STYLES["game"]),
                _widget("graph_cpu", "graph", 600, 484, 316, 220, {"source": "cpu_temp", "label": "CPU 60s", "color": "#00e5ff", "seconds": 60, "decimals": 1, "unit": "°C"}, 1),
                _widget("graph_gpu", "graph", 932, 484, 316, 220, {"source": "gpu_temp", "label": "GPU 60s", "color": "#3fb950", "seconds": 60, "decimals": 1, "unit": "°C"}, 1),
            ],
        },
    )

    # 4) Doc 720x1280
    _add(
        "doc",
        {
            "name": "Dọc 720×1280",
            "orient": "portrait",
            "background": {"type": "color", "value": "#05070c", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 24, 24, 672, 104, {"fill": "#0b0e15", "alpha": 210, "radius": 14}, 0),
                _widget("title", "text", 48, 32, 224, 48, {"text": "ASTRYX", "size": 30, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("date", "clock", 48, 80, 224, 32, {"format": "%d/%m/%Y", "size": 18, "color": "#8491a6", "font": "BeVietnamPro-Regular"}, 1),
                _widget("clock", "clock", 296, 32, 376, 80, {"format": "%H:%M:%S", "size": 48, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                _widget("cpu_gauge", "gauge", 48, 140, 276, 276, {"source": "cpu_temp", "label": "CPU", "min": 0, "max": 100, "thickness": 22, "color": "#00e5ff", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("gpu_gauge", "gauge", 396, 140, 276, 276, {"source": "gpu_temp", "label": "GPU", "min": 0, "max": 100, "thickness": 22, "color": "#00e5ff", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("cpu_load", "value", 40, 428, 304, 76, {"source": "cpu_load", "label": "TẢI CPU", "size": 34, "label_size": 14, "decimals": 1}, 1),
                _widget("cpu_power", "value", 376, 428, 304, 76, {"source": "cpu_power", "label": "CÔNG SUẤT CPU", "size": 34, "label_size": 14, "decimals": 1, "align": "right"}, 1),
                _widget("ram_load", "value", 40, 512, 304, 76, {"source": "ram_load", "label": "TẢI RAM", "size": 34, "label_size": 14, "decimals": 1}, 1),
                _widget("ram_used", "value", 376, 512, 304, 76, {"source": "ram_used_gb", "label": "RAM ĐÃ DÙNG", "size": 34, "label_size": 14, "decimals": 1, "align": "right"}, 1),
                _widget("ram_bar", "bar", 40, 596, 640, 22, {"source": "ram_load", "label": "", "show_label": False, "show_value": False, "decimals": 0, "color": "#8b5cf6"}, 1),
                _widget("water_bg", "rect", 24, 632, 672, 128, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("water_temp", "value", 48, 644, 216, 104, {"source": "water_temp", "label": "NƯỚC", "size": 52, "label_size": 14, "decimals": 1, "warn": 38, "hot": 42}, 1),
                _widget("pump", "value", 280, 660, 192, 72, {"source": "pump_rpm", "label": "BƠM", "size": 26, "label_size": 12, "decimals": 0}, 1),
                _widget("flow", "value", 480, 660, 192, 72, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 24, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                _widget("fans_bg", "rect", 24, 776, 672, 200, {"fill": "#0b0e15", "alpha": 190, "radius": 12}, 0),
                _widget("fan0", "value", 48, 792, 144, 72, {"source": "fan_0", "label": "Fan 1", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan1", "value", 208, 792, 144, 72, {"source": "fan_1", "label": "Fan 2", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan2", "value", 368, 792, 144, 72, {"source": "fan_2", "label": "Fan 3", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan3", "value", 528, 792, 144, 72, {"source": "fan_3", "label": "Fan 4", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan4", "value", 48, 880, 144, 72, {"source": "fan_4", "label": "Fan 5", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan5", "value", 208, 880, 144, 72, {"source": "fan_5", "label": "Fan 6", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("fan6", "value", 368, 880, 144, 72, {"source": "fan_6", "label": "Fan 7", "size": 22, "label_size": 12, "decimals": 0}, 1),
                _widget("pump_pwm", "value", 528, 880, 144, 72, {"source": "pump_pwm", "label": "PWM Bơm", "size": 22, "label_size": 12, "decimals": 0}, 1),
                *_quota_block(24, 992, 672, 264, **_QUOTA_STYLES["doc"]),
            ],
        },
    )

    # 5) ROG do den (ngang, ban moi rev 3 phong cach Strix): nen chem do, thanh tieu de xo cheo,
    # goc vat lech, gauge chia doan, vach tech, du CPU/GPU/RAM/Nuoc/LEAKSHIELD/AI Quota
    _add(
        "rog",
        {
            "name": "ROG Đỏ Đen",
            "orient": "landscape",
            "background": {"type": "image", "value": "bg/rog_strix_l.png", "fit": "cover"},
            "widgets": [
                # Header xo cheo kieu Strix
                _widget("hdr_tag", "rect", 16, 16, 336, 60, {"fill": "#e30019", "fill2": "#8f0012", "gradient": "horizontal", "alpha": 238, "skew": 18, "outline": "#ff3b52", "border_width": 1, "glow": 3}, 0),
                _widget("rog_brand", "text", 38, 22, 290, 48, {"text": "ROG // ASTRYX", "size": 26, "font": "ChakraPetch-Bold", "color": "#ffffff", "letter_spacing": 3, "glow": 2, "glow_color": "#ff0a2b"}, 1),
                _widget("hdr_mid", "rect", 368, 16, 616, 60, {"fill": "#120a0d", "fill2": "#1c0e14", "gradient": "horizontal", "alpha": 225, "chamfer": 12, "chamfer_corners": "tr_bl", "outline": "#6e1424", "border_width": 1, "accent_line": "bottom", "accent_color": "#ff0a2b"}, 0),
                _widget("rog_rig", "text", 388, 24, 380, 44, {"text": "X870E GLACIAL | ASTRAL 5080", "size": 15, "font": "ChakraPetch-SemiBold", "color": "#c9b3b8", "letter_spacing": 2}, 1),
                _widget("rog_fps", "value", 784, 20, 180, 52, {"source": "fps", "label": "FPS", "size": 30, "label_size": 11, "decimals": 0, "color": "#ff0a2b", "label_color": "#a38d93", "align": "right", "glow": 2}, 1),
                _widget("hdr_clk", "rect", 1000, 16, 264, 60, {"fill": "#140b0e", "alpha": 232, "skew": 18, "outline": "#ff0a2b", "border_width": 2, "glow": 3}, 0),
                _widget("rog_clock", "clock", 1020, 20, 224, 52, {"format": "%H:%M", "size": 42, "font": "ChakraPetch-Bold", "color": "#f8fafc", "align": "center"}, 1),
                # CPU Hero (trai)
                _widget("cpu_bg", "rect", 16, 92, 616, 352, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 20, "chamfer_corners": "tl_br", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 13, "pattern_spacing": 16, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("cpu_hdr", "text", 40, 108, 420, 26, {"text": "CPU // RYZEN 9 9950X3D", "size": 17, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("cpu_temp", "value", 40, 142, 336, 126, {"source": "cpu_temp", "label": "NHIỆT ĐỘ CPU", "size": 86, "label_size": 14, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 80, "hot": 90, "hot_color": "#ff0a2b", "glow": 2}, 1),
                _widget("cpu_gauge", "gauge", 404, 138, 200, 200, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 80, "hot": 90, "decimals": 0}, 1),
                _widget("cpu_load", "bar", 40, 276, 340, 62, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 18, "skew": 8, "color": "#ff0a2b", "track": "#2c141c", "warn": 85, "hot": 95, "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                _widget("cpu_power", "value", 40, 350, 140, 78, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 30, "label_size": 12, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("cpu_clock", "value", 188, 350, 152, 78, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 28, "label_size": 12, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("ram_used", "value", 348, 350, 132, 78, {"source": "ram_used_gb", "label": "RAM DÙNG", "size": 28, "label_size": 12, "decimals": 1, "color": "#e2e8f0", "label_color": "#a89298", "align": "right"}, 1),
                _widget("ram_temp", "value", 488, 350, 120, 78, {"source": "ram_temp", "label": "NHIỆT RAM", "size": 28, "label_size": 12, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298", "warn": 55, "hot": 70, "align": "right"}, 1),
                # GPU Hero (phai)
                _widget("gpu_bg", "rect", 648, 92, 616, 352, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 20, "chamfer_corners": "tr_bl", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 13, "pattern_spacing": 16, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("gpu_hdr", "text", 672, 108, 440, 26, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 17, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("gpu_temp", "value", 672, 142, 336, 126, {"source": "gpu_temp", "label": "NHIỆT ĐỘ GPU", "size": 86, "label_size": 14, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 75, "hot": 83, "hot_color": "#ff0a2b", "glow": 2}, 1),
                _widget("gpu_gauge", "gauge", 1036, 138, 200, 200, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 75, "hot": 83, "decimals": 0}, 1),
                _widget("gpu_load", "bar", 672, 276, 166, 62, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 10, "skew": 6, "color": "#ff0a2b", "track": "#2c141c", "warn": 95, "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                _widget("gpu_vram", "bar", 848, 276, 166, 62, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 10, "skew": 6, "color": "#ff5c72", "track": "#2c141c", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                _widget("gpu_power", "value", 672, 350, 180, 78, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 30, "label_size": 12, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("gpu_clock", "value", 864, 350, 180, 78, {"source": "gpu_clock", "label": "XUNG GPU", "size": 28, "label_size": 12, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("ram_load", "bar", 1052, 358, 188, 62, {"source": "ram_load", "label": "TẢI RAM", "decimals": 0, "style": "segments", "segments": 10, "skew": 6, "color": "#ff3b52", "track": "#2c141c", "thickness": 12, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Bottom Left: Nuoc + LEAKSHIELD
                _widget("wat_bg", "rect", 16, 460, 296, 244, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "bl", "outline": "#7d1828", "border_width": 1, "accent_line": "left", "accent_color": "#ff0a2b"}, 0),
                _widget("wat_hdr", "text", 34, 472, 260, 24, {"text": "LOOP // LEAKSHIELD", "size": 14, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("water_t", "value", 34, 504, 136, 86, {"source": "water_temp", "label": "NHIỆT NƯỚC", "size": 40, "label_size": 12, "decimals": 1, "color": "#3fb6e8", "label_color": "#a89298", "warn": 38, "hot": 42}, 1),
                _widget("pump_rpm", "value", 176, 504, 118, 86, {"source": "pump_rpm", "label": "BƠM", "size": 24, "label_size": 12, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("leak_p", "value", 34, 602, 260, 86, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 36, "label_size": 12, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298"}, 1),
                # Bottom Mid: Graphs
                _widget("gr_bg", "rect", 328, 460, 328, 244, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "tr_bl", "outline": "#6e1424", "border_width": 1}, 0),
                _widget("gr_cpu", "graph", 344, 474, 296, 102, {"source": "cpu_temp", "label": "CPU 60s", "color": "#ff0a2b", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_gpu", "graph", 344, 586, 296, 102, {"source": "gpu_temp", "label": "GPU 60s", "color": "#ff5c72", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                # Bottom Right: AI Quota 5 nguon x (5h + tuan)
                *_quota_block(672, 460, 592, 244, **_QUOTA_STYLES["rog"]),
            ],
        },
    )

    # 5b) ROG Strix (ngang): 3 cot chien thuat CPU / GPU / Loop+RAM + Graph & AI Quota
    _add(
        "rog_strix",
        {
            "name": "ROG Strix",
            "orient": "landscape",
            "background": {"type": "image", "value": "bg/rog_strix_l.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_tag", "rect", 16, 16, 336, 60, {"fill": "#e30019", "fill2": "#8a0010", "gradient": "horizontal", "alpha": 240, "skew": 18, "outline": "#ff3b52", "border_width": 1, "glow": 3}, 0),
                _widget("stx_brand", "text", 38, 22, 290, 48, {"text": "ROG // STRIX", "size": 28, "font": "ChakraPetch-Bold", "color": "#ffffff", "letter_spacing": 4, "glow": 2, "glow_color": "#ff0a2b"}, 1),
                _widget("hdr_mid", "rect", 368, 16, 624, 60, {"fill": "#110a0d", "alpha": 225, "chamfer": 12, "chamfer_corners": "tr_bl", "outline": "#661422", "border_width": 1, "accent_line": "bottom", "accent_color": "#ff0a2b"}, 0),
                _widget("stx_rig", "text", 388, 24, 384, 44, {"text": "CYBER HUD | X870E GLACIAL", "size": 15, "font": "ChakraPetch-SemiBold", "color": "#c2acb2", "letter_spacing": 2}, 1),
                _widget("stx_fps", "value", 788, 20, 184, 52, {"source": "fps", "label": "FPS", "size": 30, "label_size": 11, "decimals": 0, "color": "#ff0a2b", "label_color": "#9a868c", "align": "right", "glow": 2}, 1),
                _widget("hdr_clk", "rect", 1008, 16, 256, 60, {"fill": "#140a0e", "alpha": 235, "skew": 18, "outline": "#ff0a2b", "border_width": 2, "glow": 3}, 0),
                _widget("stx_clk", "clock", 1028, 20, 216, 52, {"format": "%H:%M", "size": 42, "font": "ChakraPetch-Bold", "color": "#f8fafc", "align": "center"}, 1),
                # Col 1: CPU
                _widget("cpu_bg", "rect", 16, 90, 468, 372, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 18, "chamfer_corners": "tl_br", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 14, "pattern_spacing": 16, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("cpu_hdr", "text", 38, 106, 424, 26, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 36, 144, 212, 212, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("cpu_temp", "value", 258, 144, 206, 112, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 62, "label_size": 13, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 80, "hot": 90, "hot_color": "#ff0a2b", "align": "right", "glow": 2}, 1),
                _widget("cpu_power", "value", 258, 268, 100, 88, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("cpu_clock", "value", 364, 268, 100, 88, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 22, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("cpu_load", "bar", 38, 374, 426, 70, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "skew": 8, "color": "#ff0a2b", "track": "#2c141c", "warn": 85, "hot": 95, "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Col 2: GPU
                _widget("gpu_bg", "rect", 500, 90, 468, 372, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 18, "chamfer_corners": "tr_bl", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 14, "pattern_spacing": 16, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("gpu_hdr", "text", 522, 106, 424, 26, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 520, 144, 212, 212, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("gpu_temp", "value", 742, 144, 206, 112, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 62, "label_size": 13, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 75, "hot": 83, "hot_color": "#ff0a2b", "align": "right", "glow": 2}, 1),
                _widget("gpu_power", "value", 742, 268, 100, 88, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("gpu_clock", "value", 848, 268, 100, 88, {"source": "gpu_clock", "label": "XUNG GPU", "size": 22, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("gpu_load", "bar", 522, 374, 206, 70, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "color": "#ff0a2b", "track": "#2c141c", "warn": 95, "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                _widget("gpu_vram", "bar", 742, 374, 206, 70, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "color": "#ff5c72", "track": "#2c141c", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Col 3 Top: Water & LEAKSHIELD
                _widget("wat_bg", "rect", 984, 90, 280, 206, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "tr", "outline": "#8a182b", "border_width": 1, "accent_line": "left", "accent_color": "#ff0a2b"}, 0),
                _widget("wat_hdr", "text", 1002, 102, 244, 24, {"text": "LOOP // LEAKSHIELD", "size": 14, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("water_temp", "value", 1002, 132, 136, 78, {"source": "water_temp", "label": "NƯỚC", "size": 40, "label_size": 11, "decimals": 1, "color": "#3fb6e8", "label_color": "#a89298", "warn": 38, "hot": 42}, 1),
                _widget("pump_rpm", "value", 1144, 132, 102, 78, {"source": "pump_rpm", "label": "BƠM", "size": 22, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("leak_pressure", "value", 1002, 218, 244, 66, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 32, "label_size": 11, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298"}, 1),
                # Col 3 Bottom: RAM
                _widget("ram_bg", "rect", 984, 310, 280, 152, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "bl", "outline": "#661422", "border_width": 1}, 0),
                _widget("ram_hdr", "text", 1002, 320, 244, 22, {"text": "MEMORY // DDR5", "size": 13, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 1002, 346, 134, 54, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 26, "label_size": 11, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("ram_temp", "value", 1142, 346, 104, 54, {"source": "ram_temp", "label": "NHIỆT", "size": 26, "label_size": 11, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 1002, 406, 244, 46, {"source": "ram_load", "label": "RAM", "decimals": 0, "style": "segments", "segments": 14, "skew": 6, "color": "#ff3b52", "track": "#2c141c", "thickness": 10, "label_size": 12, "value_size": 16, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Bottom Left: Graphs
                _widget("gr_bg", "rect", 16, 476, 500, 228, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "bl", "outline": "#6e1424", "border_width": 1}, 0),
                _widget("gr_cpu", "graph", 32, 492, 226, 196, {"source": "cpu_temp", "label": "CPU 60s", "color": "#ff0a2b", "fill_alpha": 65, "line_width": 3, "glow": 4, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_gpu", "graph", 274, 492, 226, 196, {"source": "gpu_temp", "label": "GPU 60s", "color": "#ff5c72", "fill_alpha": 65, "line_width": 3, "glow": 4, "seconds": 60, "decimals": 1}, 1),
                # Bottom Right: AI Quota
                *_quota_block(532, 476, 732, 228, **_QUOTA_STYLES["rog_strix"]),
            ],
        },
    )

    # 5c) ROG Strix doc (720x1280)
    _add(
        "rog_strix_doc",
        {
            "name": "ROG Strix dọc",
            "orient": "portrait",
            "background": {"type": "image", "value": "bg/rog_strix_p.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_bg", "rect", 16, 16, 688, 112, {"fill": "#140a0e", "fill2": "#1f0e15", "gradient": "horizontal", "alpha": 232, "chamfer": 16, "chamfer_corners": "tr_bl", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("hdr_tag", "rect", 32, 26, 286, 44, {"fill": "#e30019", "fill2": "#8f0012", "gradient": "horizontal", "alpha": 240, "skew": 14}, 0),
                _widget("stx_brand", "text", 48, 30, 252, 36, {"text": "ROG // STRIX", "size": 24, "font": "ChakraPetch-Bold", "color": "#ffffff", "letter_spacing": 3}, 1),
                _widget("stx_date", "clock", 36, 78, 220, 36, {"format": "%d/%m/%Y", "size": 20, "font": "ChakraPetch-SemiBold", "color": "#c9b3b8"}, 1),
                _widget("stx_fps", "value", 268, 72, 160, 46, {"source": "fps", "label": "FPS", "size": 26, "label_size": 11, "decimals": 0, "color": "#ff0a2b", "label_color": "#a89298", "align": "right", "glow": 2}, 1),
                _widget("stx_clk", "clock", 444, 26, 240, 92, {"format": "%H:%M", "size": 68, "font": "ChakraPetch-Bold", "color": "#ffffff", "align": "right"}, 1),
                # CPU
                _widget("cpu_bg", "rect", 16, 144, 688, 244, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 18, "chamfer_corners": "tl_br", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 13, "pattern_spacing": 16, "accent_line": "left", "accent_color": "#ff0a2b"}, 0),
                _widget("cpu_hdr", "text", 36, 156, 648, 24, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 36, 190, 184, 184, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("cpu_temp", "value", 236, 190, 218, 108, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 80, "hot": 90, "hot_color": "#ff0a2b", "glow": 2}, 1),
                _widget("cpu_power", "value", 468, 190, 216, 50, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("cpu_clock", "value", 468, 248, 216, 50, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 22, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("cpu_load", "bar", 236, 310, 448, 64, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "skew": 8, "color": "#ff0a2b", "track": "#2c141c", "warn": 85, "hot": 95, "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # GPU
                _widget("gpu_bg", "rect", 16, 404, 688, 256, {"fill": "#120a0e", "fill2": "#1c0d14", "gradient": "diagonal", "alpha": 228, "chamfer": 18, "chamfer_corners": "tr_bl", "outline": "#ff0a2b", "border_width": 2, "glow": 3, "pattern": "stripes", "pattern_color": "#ff0a2b", "pattern_alpha": 13, "pattern_spacing": 16, "accent_line": "left", "accent_color": "#ff0a2b"}, 0),
                _widget("gpu_hdr", "text", 36, 416, 648, 24, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 36, 452, 192, 192, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b", "track": "#2c141c", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("gpu_temp", "value", 244, 452, 212, 112, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "color": "#ffffff", "label_color": "#a89298", "warn": 75, "hot": 83, "hot_color": "#ff0a2b", "glow": 2}, 1),
                _widget("gpu_power", "value", 472, 452, 212, 52, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("gpu_clock", "value", 472, 512, 212, 52, {"source": "gpu_clock", "label": "XUNG GPU", "size": 22, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("gpu_load", "bar", 244, 576, 216, 68, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "color": "#ff0a2b", "track": "#2c141c", "warn": 95, "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                _widget("gpu_vram", "bar", 472, 576, 212, 68, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "color": "#ff5c72", "track": "#2c141c", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Water + RAM
                _widget("wat_bg", "rect", 16, 676, 380, 188, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "tl_br", "outline": "#8a182b", "border_width": 1, "accent_line": "top", "accent_color": "#ff0a2b"}, 0),
                _widget("wat_hdr", "text", 34, 688, 344, 22, {"text": "LOOP // LEAKSHIELD", "size": 14, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("water_temp", "value", 34, 718, 168, 72, {"source": "water_temp", "label": "NHIỆT NƯỚC", "size": 40, "label_size": 11, "decimals": 1, "color": "#3fb6e8", "label_color": "#a89298", "warn": 38, "hot": 42}, 1),
                _widget("pump_rpm", "value", 210, 718, 168, 72, {"source": "pump_rpm", "label": "BƠM", "size": 24, "label_size": 11, "decimals": 0, "color": "#f4f7fc", "label_color": "#a89298", "align": "right"}, 1),
                _widget("leak_pressure", "value", 34, 796, 344, 56, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 30, "label_size": 11, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298"}, 1),
                _widget("ram_bg", "rect", 412, 676, 292, 188, {"fill": "#120a0e", "alpha": 228, "chamfer": 14, "chamfer_corners": "tr_bl", "outline": "#6e1424", "border_width": 1}, 0),
                _widget("ram_hdr", "text", 430, 688, 256, 22, {"text": "MEMORY // DDR5", "size": 14, "font": "ChakraPetch-Bold", "color": "#ff3b52", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 430, 718, 128, 72, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 28, "label_size": 11, "decimals": 1, "color": "#f4f7fc", "label_color": "#a89298"}, 1),
                _widget("ram_temp", "value", 564, 718, 122, 72, {"source": "ram_temp", "label": "NHIỆT", "size": 28, "label_size": 11, "decimals": 1, "color": "#ff6b7d", "label_color": "#a89298", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 430, 798, 256, 54, {"source": "ram_load", "label": "TẢI RAM", "decimals": 0, "style": "segments", "segments": 14, "skew": 6, "color": "#ff3b52", "track": "#2c141c", "thickness": 12, "label_size": 12, "value_size": 17, "label_font": "ChakraPetch-SemiBold", "label_color": "#b8a0a6"}, 1),
                # Graphs
                _widget("gr_bg", "rect", 16, 880, 688, 136, {"fill": "#120a0e", "alpha": 228, "chamfer": 12, "chamfer_corners": "bl", "outline": "#6e1424", "border_width": 1}, 0),
                _widget("gr_cpu", "graph", 34, 892, 318, 112, {"source": "cpu_temp", "label": "CPU 60s", "color": "#ff0a2b", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_gpu", "graph", 368, 892, 318, 112, {"source": "gpu_temp", "label": "GPU 60s", "color": "#ff5c72", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                # AI Quota
                *_quota_block(16, 1032, 688, 232, **_QUOTA_STYLES["rog_strix_doc"]),
            ],
        },
    )

    # 5d) ROG Glacial (ngang): xanh den tinh the bang, vien bac, nhan #3FB6E8 + chut do ROG
    _add(
        "rog_glacial",
        {
            "name": "ROG Glacial",
            "orient": "landscape",
            "background": {"type": "image", "value": "bg/rog_glacial_l.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_tag", "rect", 16, 16, 356, 60, {"fill": "#0f2030", "fill2": "#19354d", "gradient": "horizontal", "alpha": 225, "skew": 14, "outline": "#62cefa", "border_width": 1, "glow": 3, "accent_line": "bottom", "accent_color": "#e30019"}, 0),
                _widget("glc_brand", "text", 38, 22, 310, 48, {"text": "ROG // GLACIAL", "size": 26, "font": "ChakraPetch-Bold", "color": "#edf6fc", "letter_spacing": 3, "glow": 2, "glow_color": "#3fb6e8"}, 1),
                _widget("hdr_mid", "rect", 388, 16, 584, 60, {"fill": "#0d1824", "alpha": 212, "chamfer": 12, "chamfer_corners": "tr_bl", "outline": "#4e92b5", "border_width": 1, "accent_line": "bottom", "accent_color": "#3fb6e8"}, 0),
                _widget("glc_rig", "text", 408, 24, 368, 44, {"text": "CROSSHAIR X870E GLACIAL", "size": 15, "font": "ChakraPetch-SemiBold", "color": "#9fd3ee", "letter_spacing": 2}, 1),
                _widget("glc_fps", "value", 784, 20, 168, 52, {"source": "fps", "label": "FPS", "size": 30, "label_size": 11, "decimals": 0, "color": "#62cefa", "label_color": "#8cb6ce", "align": "right", "glow": 2}, 1),
                _widget("hdr_clk", "rect", 988, 16, 276, 60, {"fill": "#0f1e2e", "alpha": 222, "skew": 14, "outline": "#9ad2f5", "border_width": 1, "glow": 2}, 0),
                _widget("glc_clk", "clock", 1008, 20, 236, 52, {"format": "%H:%M", "size": 42, "font": "ChakraPetch-Bold", "color": "#edf6fc", "align": "center"}, 1),
                # Left Pillar: Custom Loop Water + LEAKSHIELD + RAM
                _widget("wat_bg", "rect", 16, 92, 304, 224, {"fill": "#0d1926", "fill2": "#142a3d", "gradient": "diagonal", "alpha": 218, "chamfer": 16, "chamfer_corners": "tl_br", "outline": "#3fb6e8", "border_width": 2, "glow": 3, "pattern": "hex", "pattern_color": "#9ad2f5", "pattern_alpha": 12, "pattern_spacing": 20, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("wat_hdr", "text", 34, 104, 268, 22, {"text": "CRYOGEN // LEAKSHIELD", "size": 13, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("wat_gauge", "gauge", 32, 132, 126, 126, {"source": "water_temp", "label": "NƯỚC", "min": 20, "max": 50, "thickness": 12, "style": "segments", "segments": 24, "glow": 3, "color": "#3fb6e8", "track": "#162d40", "warn": 38, "hot": 42, "decimals": 1}, 1),
                _widget("pump_rpm", "value", 166, 136, 136, 56, {"source": "pump_rpm", "label": "BƠM", "size": 24, "label_size": 11, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("leak_pressure", "value", 166, 198, 136, 58, {"source": "leak_pressure", "label": "LEAKSHIELD", "size": 22, "label_size": 11, "decimals": 1, "color": "#62cefa", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("water_temp", "value", 34, 262, 268, 44, {"source": "water_temp", "label": "T_SENSOR", "size": 26, "label_size": 10, "decimals": 1, "color": "#9ee2fd", "label_color": "#8cb6ce", "warn": 38, "hot": 42}, 1),
                _widget("ram_bg", "rect", 16, 330, 304, 138, {"fill": "#0d1926", "fill2": "#132638", "gradient": "vertical", "alpha": 218, "chamfer": 14, "chamfer_corners": "bl", "outline": "#6eb4d6", "border_width": 1, "pattern": "grid", "pattern_color": "#9ad2f5", "pattern_alpha": 10, "pattern_spacing": 18}, 0),
                _widget("ram_hdr", "text", 34, 340, 268, 20, {"text": "MEMORY // DDR5", "size": 13, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 34, 364, 140, 48, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 24, "label_size": 10, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce"}, 1),
                _widget("ram_temp", "value", 180, 364, 122, 48, {"source": "ram_temp", "label": "NHIỆT", "size": 24, "label_size": 10, "decimals": 1, "color": "#9ee2fd", "label_color": "#8cb6ce", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 34, 416, 268, 42, {"source": "ram_load", "label": "RAM", "decimals": 0, "style": "segments", "segments": 16, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "thickness": 10, "label_size": 11, "value_size": 15, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # Center: CPU
                _widget("cpu_bg", "rect", 336, 92, 456, 376, {"fill": "#0d1926", "fill2": "#152b3f", "gradient": "diagonal", "alpha": 218, "chamfer": 16, "chamfer_corners": "tr_bl", "outline": "#7cc6e8", "border_width": 2, "glow": 3, "pattern": "hex", "pattern_color": "#9ad2f5", "pattern_alpha": 12, "pattern_spacing": 22, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("cpu_hdr", "text", 358, 108, 412, 24, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 356, 144, 204, 204, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 28, "glow": 3, "color": "#3fb6e8", "track": "#162d40", "warn": 80, "hot": 90, "hot_color": "#e30019", "decimals": 1}, 1),
                _widget("cpu_temp", "value", 570, 144, 200, 110, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 60, "label_size": 12, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "warn": 80, "hot": 90, "hot_color": "#ff2442", "align": "right", "glow": 2}, 1),
                _widget("cpu_power", "value", 570, 266, 96, 82, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 22, "label_size": 10, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce"}, 1),
                _widget("cpu_clock", "value", 672, 266, 98, 82, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 21, "label_size": 10, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("cpu_load", "bar", 358, 374, 412, 74, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "warn": 85, "hot": 95, "hot_color": "#ff2442", "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # Right: GPU
                _widget("gpu_bg", "rect", 808, 92, 456, 376, {"fill": "#0d1926", "fill2": "#152b3f", "gradient": "diagonal", "alpha": 218, "chamfer": 16, "chamfer_corners": "tr_bl", "outline": "#7cc6e8", "border_width": 2, "glow": 3, "pattern": "hex", "pattern_color": "#9ad2f5", "pattern_alpha": 12, "pattern_spacing": 22, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("gpu_hdr", "text", 830, 108, 412, 24, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 828, 144, 204, 204, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 28, "glow": 3, "color": "#62cefa", "track": "#162d40", "warn": 75, "hot": 83, "hot_color": "#e30019", "decimals": 1}, 1),
                _widget("gpu_temp", "value", 1042, 144, 200, 110, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 60, "label_size": 12, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "warn": 75, "hot": 83, "hot_color": "#ff2442", "align": "right", "glow": 2}, 1),
                _widget("gpu_power", "value", 1042, 266, 96, 82, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 22, "label_size": 10, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce"}, 1),
                _widget("gpu_clock", "value", 1144, 266, 98, 82, {"source": "gpu_clock", "label": "XUNG GPU", "size": 21, "label_size": 10, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("gpu_load", "bar", 830, 374, 198, 74, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "warn": 95, "hot_color": "#ff2442", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                _widget("gpu_vram", "bar", 1044, 374, 198, 74, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "radius": 2, "color": "#9ee2fd", "track": "#162d40", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # Bottom Left: Thermal Graphs
                _widget("gr_bg", "rect", 16, 484, 464, 220, {"fill": "#0d1926", "alpha": 218, "chamfer": 14, "chamfer_corners": "bl", "outline": "#4e92b5", "border_width": 1}, 0),
                _widget("gr_cpu", "graph", 32, 498, 208, 192, {"source": "cpu_temp", "label": "CPU 60s", "color": "#3fb6e8", "fill_alpha": 60, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_gpu", "graph", 256, 498, 208, 192, {"source": "gpu_temp", "label": "GPU 60s", "color": "#9ee2fd", "fill_alpha": 60, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                # Bottom Right: AI Quota
                *_quota_block(496, 484, 768, 220, **_QUOTA_STYLES["rog_glacial"]),
            ],
        },
    )

    # 5e) ROG Glacial doc (720x1280)
    _add(
        "rog_glacial_doc",
        {
            "name": "ROG Glacial dọc",
            "orient": "portrait",
            "background": {"type": "image", "value": "bg/rog_glacial_p.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_bg", "rect", 16, 16, 688, 112, {"fill": "#0d1926", "fill2": "#162d42", "gradient": "horizontal", "alpha": 225, "chamfer": 16, "chamfer_corners": "tr_bl", "outline": "#62cefa", "border_width": 2, "glow": 3, "accent_line": "left", "accent_color": "#e30019"}, 0),
                _widget("glc_brand", "text", 36, 28, 340, 40, {"text": "ROG // GLACIAL", "size": 26, "font": "ChakraPetch-Bold", "color": "#edf6fc", "letter_spacing": 3, "glow": 2, "glow_color": "#3fb6e8"}, 1),
                _widget("glc_date", "clock", 36, 76, 220, 36, {"format": "%d/%m/%Y", "size": 20, "font": "ChakraPetch-SemiBold", "color": "#9fd3ee"}, 1),
                _widget("glc_fps", "value", 268, 72, 160, 44, {"source": "fps", "label": "FPS", "size": 26, "label_size": 11, "decimals": 0, "color": "#62cefa", "label_color": "#8cb6ce", "align": "right", "glow": 2}, 1),
                _widget("glc_clk", "clock", 444, 26, 240, 92, {"format": "%H:%M", "size": 68, "font": "ChakraPetch-Bold", "color": "#edf6fc", "align": "right"}, 1),
                # CPU
                _widget("cpu_bg", "rect", 16, 144, 688, 244, {"fill": "#0d1926", "fill2": "#152b3f", "gradient": "diagonal", "alpha": 218, "chamfer": 16, "chamfer_corners": "tl_br", "outline": "#7cc6e8", "border_width": 2, "glow": 3, "pattern": "hex", "pattern_color": "#9ad2f5", "pattern_alpha": 12, "pattern_spacing": 22, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("cpu_hdr", "text", 36, 156, 648, 24, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 36, 190, 184, 184, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 28, "glow": 3, "color": "#3fb6e8", "track": "#162d40", "warn": 80, "hot": 90, "hot_color": "#ff2442", "decimals": 1}, 1),
                _widget("cpu_temp", "value", 236, 190, 218, 108, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "warn": 80, "hot": 90, "hot_color": "#ff2442", "glow": 2}, 1),
                _widget("cpu_power", "value", 468, 190, 216, 50, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("cpu_clock", "value", 468, 248, 216, 50, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 22, "label_size": 11, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("cpu_load", "bar", 236, 310, 448, 64, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "warn": 85, "hot": 95, "hot_color": "#ff2442", "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # GPU
                _widget("gpu_bg", "rect", 16, 404, 688, 256, {"fill": "#0d1926", "fill2": "#152b3f", "gradient": "diagonal", "alpha": 218, "chamfer": 16, "chamfer_corners": "tr_bl", "outline": "#7cc6e8", "border_width": 2, "glow": 3, "pattern": "hex", "pattern_color": "#9ad2f5", "pattern_alpha": 12, "pattern_spacing": 22, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("gpu_hdr", "text", 36, 416, 648, 24, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 36, 452, 192, 192, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 28, "glow": 3, "color": "#62cefa", "track": "#162d40", "warn": 75, "hot": 83, "hot_color": "#ff2442", "decimals": 1}, 1),
                _widget("gpu_temp", "value", 244, 452, 212, 112, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "warn": 75, "hot": 83, "hot_color": "#ff2442", "glow": 2}, 1),
                _widget("gpu_power", "value", 472, 452, 212, 52, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("gpu_clock", "value", 472, 512, 212, 52, {"source": "gpu_clock", "label": "XUNG GPU", "size": 22, "label_size": 11, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("gpu_load", "bar", 244, 576, 216, 68, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "warn": 95, "hot_color": "#ff2442", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                _widget("gpu_vram", "bar", 472, 576, 212, 68, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "radius": 2, "color": "#9ee2fd", "track": "#162d40", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # Water + RAM
                _widget("wat_bg", "rect", 16, 676, 380, 188, {"fill": "#0d1926", "alpha": 220, "chamfer": 14, "chamfer_corners": "tl_br", "outline": "#3fb6e8", "border_width": 2, "glow": 2, "accent_line": "top", "accent_color": "#3fb6e8"}, 0),
                _widget("wat_hdr", "text", 34, 688, 344, 22, {"text": "CRYOGEN // LEAKSHIELD", "size": 14, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("water_temp", "value", 34, 718, 168, 72, {"source": "water_temp", "label": "NHIỆT NƯỚC", "size": 40, "label_size": 11, "decimals": 1, "color": "#3fb6e8", "label_color": "#8cb6ce", "warn": 38, "hot": 42, "hot_color": "#ff2442"}, 1),
                _widget("pump_rpm", "value", 210, 718, 168, 72, {"source": "pump_rpm", "label": "BƠM", "size": 24, "label_size": 11, "decimals": 0, "color": "#edf6fc", "label_color": "#8cb6ce", "align": "right"}, 1),
                _widget("leak_pressure", "value", 34, 796, 344, 56, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 30, "label_size": 11, "decimals": 1, "color": "#9ee2fd", "label_color": "#8cb6ce"}, 1),
                _widget("ram_bg", "rect", 412, 676, 292, 188, {"fill": "#0d1926", "alpha": 220, "chamfer": 14, "chamfer_corners": "tr_bl", "outline": "#4e92b5", "border_width": 1, "pattern": "grid", "pattern_color": "#9ad2f5", "pattern_alpha": 10, "pattern_spacing": 18}, 0),
                _widget("ram_hdr", "text", 430, 688, 256, 22, {"text": "MEMORY // DDR5", "size": 14, "font": "ChakraPetch-Bold", "color": "#62cefa", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 430, 718, 128, 72, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 28, "label_size": 11, "decimals": 1, "color": "#edf6fc", "label_color": "#8cb6ce"}, 1),
                _widget("ram_temp", "value", 564, 718, 122, 72, {"source": "ram_temp", "label": "NHIỆT", "size": 28, "label_size": 11, "decimals": 1, "color": "#9ee2fd", "label_color": "#8cb6ce", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 430, 798, 256, 54, {"source": "ram_load", "label": "TẢI RAM", "decimals": 0, "style": "segments", "segments": 14, "radius": 2, "color": "#3fb6e8", "track": "#162d40", "thickness": 12, "label_size": 12, "value_size": 17, "label_font": "ChakraPetch-SemiBold", "label_color": "#8cb6ce"}, 1),
                # Graphs
                _widget("gr_bg", "rect", 16, 880, 688, 136, {"fill": "#0d1926", "alpha": 218, "chamfer": 12, "chamfer_corners": "bl", "outline": "#4e92b5", "border_width": 1}, 0),
                _widget("gr_cpu", "graph", 34, 892, 318, 112, {"source": "cpu_temp", "label": "CPU 60s", "color": "#3fb6e8", "fill_alpha": 60, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_gpu", "graph", 368, 892, 318, 112, {"source": "gpu_temp", "label": "GPU 60s", "color": "#9ee2fd", "fill_alpha": 60, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                # AI Quota
                *_quota_block(16, 1032, 688, 232, **_QUOTA_STYLES["rog_glacial_doc"]),
            ],
        },
    )

    # 5f) ROG Astral (ngang): than chi kim loai xuoc ngang, lăng kính do->tim->xanh, GPU trung tam
    _add(
        "rog_astral",
        {
            "name": "ROG Astral",
            "orient": "landscape",
            "background": {"type": "image", "value": "bg/rog_astral_l.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_tag", "rect", 16, 16, 360, 60, {"fill": "#151720", "fill2": "#212432", "gradient": "horizontal", "alpha": 235, "skew": 14, "outline": "prism", "border_width": 2, "glow": 3, "accent_line": "bottom", "accent_color": "prism"}, 0),
                _widget("ast_brand", "text", 38, 22, 312, 48, {"text": "ROG // ASTRAL", "size": 26, "font": "ChakraPetch-Bold", "color": "prism", "letter_spacing": 3, "glow": 2}, 1),
                _widget("hdr_mid", "rect", 392, 16, 568, 60, {"fill": "#12141b", "alpha": 225, "chamfer": 10, "chamfer_corners": "tl_br", "outline": "#747d94", "border_width": 1, "pattern": "brushed", "pattern_color": "#dce4f4", "pattern_alpha": 12, "pattern_spacing": 12, "accent_line": "top", "accent_color": "prism"}, 0),
                _widget("ast_rig", "text", 412, 24, 356, 44, {"text": "ROG ASTRAL RTX 5080 | EDITION", "size": 15, "font": "ChakraPetch-SemiBold", "color": "#c6cddc", "letter_spacing": 2}, 1),
                _widget("ast_fps", "value", 776, 20, 168, 52, {"source": "fps", "label": "FPS", "size": 30, "label_size": 11, "decimals": 0, "prism": True, "label_color": "#9ca4b8", "align": "right", "glow": 2}, 1),
                _widget("hdr_clk", "rect", 976, 16, 288, 60, {"fill": "#151720", "alpha": 232, "skew": 14, "outline": "#9aa4bc", "border_width": 1, "glow": 2}, 0),
                _widget("ast_clk", "clock", 996, 20, 248, 52, {"format": "%H:%M", "size": 42, "font": "ChakraPetch-Bold", "color": "#f2f4f8", "align": "center"}, 1),
                # Col 1: GPU Astral Hero (trai)
                _widget("gpu_bg", "rect", 16, 92, 472, 376, {"fill": "#13151c", "fill2": "#1d202b", "gradient": "vertical", "alpha": 228, "chamfer": 12, "chamfer_corners": "tl_br", "outline": "#9ba4bc", "border_width": 2, "glow": 2, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 14, "pattern_spacing": 12, "accent_line": "top", "accent_color": "prism"}, 0),
                _widget("gpu_hdr", "text", 38, 108, 428, 24, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#e2e8f6", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 36, 144, 212, 212, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "prism": True, "glow": 3, "track": "#222532", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("gpu_temp", "value", 258, 144, 208, 112, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 62, "label_size": 12, "decimals": 1, "prism": True, "label_color": "#9ca4b8", "warn": 75, "hot": 83, "align": "right", "glow": 2}, 1),
                _widget("gpu_power", "value", 258, 266, 100, 84, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 10, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8"}, 1),
                _widget("gpu_clock", "value", 366, 266, 100, 84, {"source": "gpu_clock", "label": "XUNG GPU", "size": 22, "label_size": 10, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("gpu_load", "bar", 38, 374, 206, 74, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "prism": True, "track": "#222532", "warn": 95, "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                _widget("gpu_vram", "bar", 260, 374, 206, 74, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "prism": True, "track": "#222532", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # Col 2: CPU
                _widget("cpu_bg", "rect", 504, 92, 456, 376, {"fill": "#13151c", "fill2": "#1d202b", "gradient": "vertical", "alpha": 228, "chamfer": 12, "chamfer_corners": "tr_bl", "outline": "#8b94ab", "border_width": 2, "glow": 2, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 14, "pattern_spacing": 12, "accent_line": "top", "accent_color": "prism"}, 0),
                _widget("cpu_hdr", "text", 526, 108, 412, 24, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#e2e8f6", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 524, 144, 204, 204, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 18, "style": "segments", "segments": 24, "prism": True, "glow": 3, "track": "#222532", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("cpu_temp", "value", 738, 144, 200, 112, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 60, "label_size": 12, "decimals": 1, "prism": True, "label_color": "#9ca4b8", "warn": 80, "hot": 90, "align": "right", "glow": 2}, 1),
                _widget("cpu_power", "value", 738, 266, 96, 84, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 10, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8"}, 1),
                _widget("cpu_clock", "value", 840, 266, 98, 84, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 21, "label_size": 10, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("cpu_load", "bar", 526, 374, 412, 74, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "skew": 6, "prism": True, "track": "#222532", "warn": 85, "hot": 95, "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # Col 3: Water + RAM
                _widget("wat_bg", "rect", 976, 92, 288, 204, {"fill": "#13151c", "fill2": "#1b1e28", "gradient": "vertical", "alpha": 228, "chamfer": 10, "chamfer_corners": "tr", "outline": "#7b849b", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 12, "pattern_spacing": 12, "accent_line": "left", "accent_color": "prism"}, 0),
                _widget("wat_hdr", "text", 994, 104, 252, 22, {"text": "LOOP // LEAKSHIELD", "size": 13, "font": "ChakraPetch-Bold", "color": "#c792ff", "letter_spacing": 2}, 1),
                _widget("water_temp", "value", 994, 134, 140, 76, {"source": "water_temp", "label": "NHIỆT NƯỚC", "size": 38, "label_size": 11, "decimals": 1, "color": "#38bdf8", "label_color": "#9ca4b8", "warn": 38, "hot": 42}, 1),
                _widget("pump_rpm", "value", 1140, 134, 106, 76, {"source": "pump_rpm", "label": "BƠM", "size": 22, "label_size": 11, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("leak_pressure", "value", 994, 218, 252, 64, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 30, "label_size": 11, "decimals": 1, "color": "#c792ff", "label_color": "#9ca4b8"}, 1),
                _widget("ram_bg", "rect", 976, 310, 288, 158, {"fill": "#13151c", "alpha": 228, "chamfer": 10, "chamfer_corners": "bl", "outline": "#747d94", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 12, "pattern_spacing": 12}, 0),
                _widget("ram_hdr", "text", 994, 320, 252, 22, {"text": "MEMORY // DDR5", "size": 13, "font": "ChakraPetch-Bold", "color": "#7dd3fc", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 994, 346, 138, 56, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 26, "label_size": 11, "decimals": 1, "color": "#f2f4f8", "label_color": "#9ca4b8"}, 1),
                _widget("ram_temp", "value", 1138, 346, 108, 56, {"source": "ram_temp", "label": "NHIỆT", "size": 26, "label_size": 11, "decimals": 1, "color": "#c792ff", "label_color": "#9ca4b8", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 994, 408, 252, 48, {"source": "ram_load", "label": "RAM", "decimals": 0, "style": "segments", "segments": 14, "skew": 6, "prism": True, "track": "#222532", "thickness": 10, "label_size": 12, "value_size": 16, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # Bottom Left: Graphs
                _widget("gr_bg", "rect", 16, 484, 480, 220, {"fill": "#13151c", "alpha": 228, "chamfer": 10, "chamfer_corners": "bl", "outline": "#747d94", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 10, "pattern_spacing": 12}, 0),
                _widget("gr_gpu", "graph", 32, 498, 216, 192, {"source": "gpu_temp", "label": "GPU 60s", "color": "#a855f7", "fill_alpha": 65, "line_width": 3, "glow": 4, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_cpu", "graph", 264, 498, 216, 192, {"source": "cpu_temp", "label": "CPU 60s", "color": "#38bdf8", "fill_alpha": 65, "line_width": 3, "glow": 4, "seconds": 60, "decimals": 1}, 1),
                # Bottom Right: AI Quota
                *_quota_block(512, 484, 752, 220, **_QUOTA_STYLES["rog_astral"]),
            ],
        },
    )

    # 5g) ROG Astral doc (720x1280): GPU Astral len dau + CPU + Loop/LEAKSHIELD/RAM + Graph + Quota
    _add(
        "rog_astral_doc",
        {
            "name": "ROG Astral dọc",
            "orient": "portrait",
            "background": {"type": "image", "value": "bg/rog_astral_p.png", "fit": "cover"},
            "widgets": [
                # Header
                _widget("hdr_bg", "rect", 16, 16, 688, 112, {"fill": "#14161e", "fill2": "#1f2230", "gradient": "horizontal", "alpha": 232, "chamfer": 12, "chamfer_corners": "tl_br", "outline": "prism", "border_width": 2, "glow": 3, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 12, "pattern_spacing": 12, "accent_line": "bottom", "accent_color": "prism"}, 0),
                _widget("ast_brand", "text", 36, 26, 350, 42, {"text": "ROG // ASTRAL", "size": 26, "font": "ChakraPetch-Bold", "color": "prism", "letter_spacing": 3, "glow": 2}, 1),
                _widget("ast_date", "clock", 36, 76, 220, 36, {"format": "%d/%m/%Y", "size": 20, "font": "ChakraPetch-SemiBold", "color": "#c6cddc"}, 1),
                _widget("ast_fps", "value", 268, 72, 160, 44, {"source": "fps", "label": "FPS", "size": 26, "label_size": 11, "decimals": 0, "prism": True, "label_color": "#9ca4b8", "align": "right", "glow": 2}, 1),
                _widget("ast_clk", "clock", 444, 26, 240, 92, {"format": "%H:%M", "size": 68, "font": "ChakraPetch-Bold", "color": "#f2f4f8", "align": "right"}, 1),
                # GPU First (Astral spotlight)
                _widget("gpu_bg", "rect", 16, 144, 688, 256, {"fill": "#13151c", "fill2": "#1d202b", "gradient": "vertical", "alpha": 228, "chamfer": 12, "chamfer_corners": "tl_br", "outline": "#9ba4bc", "border_width": 2, "glow": 2, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 14, "pattern_spacing": 12, "accent_line": "top", "accent_color": "prism"}, 0),
                _widget("gpu_hdr", "text", 36, 156, 648, 24, {"text": "GPU // ROG ASTRAL RTX 5080", "size": 16, "font": "ChakraPetch-Bold", "color": "#e2e8f6", "letter_spacing": 2}, 1),
                _widget("gpu_gauge", "gauge", 36, 192, 192, 192, {"source": "gpu_temp", "label": "GPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 24, "prism": True, "glow": 3, "track": "#222532", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("gpu_temp", "value", 244, 192, 212, 112, {"source": "gpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "prism": True, "label_color": "#9ca4b8", "warn": 75, "hot": 83, "glow": 2}, 1),
                _widget("gpu_power", "value", 472, 192, 212, 52, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("gpu_clock", "value", 472, 252, 212, 52, {"source": "gpu_clock", "label": "XUNG GPU", "size": 22, "label_size": 11, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("gpu_load", "bar", 244, 316, 216, 68, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "prism": True, "track": "#222532", "warn": 95, "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                _widget("gpu_vram", "bar", 472, 316, 212, 68, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "style": "segments", "segments": 12, "skew": 6, "prism": True, "track": "#222532", "thickness": 14, "label_size": 12, "value_size": 18, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # CPU Second
                _widget("cpu_bg", "rect", 16, 416, 688, 244, {"fill": "#13151c", "fill2": "#1d202b", "gradient": "vertical", "alpha": 228, "chamfer": 12, "chamfer_corners": "tr_bl", "outline": "#8b94ab", "border_width": 2, "glow": 2, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 14, "pattern_spacing": 12, "accent_line": "top", "accent_color": "prism"}, 0),
                _widget("cpu_hdr", "text", 36, 428, 648, 24, {"text": "CPU // RYZEN 9 9950X3D", "size": 16, "font": "ChakraPetch-Bold", "color": "#e2e8f6", "letter_spacing": 2}, 1),
                _widget("cpu_gauge", "gauge", 36, 462, 184, 184, {"source": "cpu_temp", "label": "CPU °C", "min": 20, "max": 100, "thickness": 16, "style": "segments", "segments": 24, "prism": True, "glow": 3, "track": "#222532", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("cpu_temp", "value", 236, 462, 218, 108, {"source": "cpu_temp", "label": "NHIỆT ĐỘ", "size": 68, "label_size": 13, "decimals": 1, "prism": True, "label_color": "#9ca4b8", "warn": 80, "hot": 90, "glow": 2}, 1),
                _widget("cpu_power", "value", 468, 462, 216, 50, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 24, "label_size": 11, "decimals": 1, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("cpu_clock", "value", 468, 520, 216, 50, {"source": "cpu_clock", "label": "XUNG NHỊP", "size": 22, "label_size": 11, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("cpu_load", "bar", 236, 582, 448, 64, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "style": "segments", "segments": 20, "skew": 6, "prism": True, "track": "#222532", "warn": 85, "hot": 95, "thickness": 14, "label_size": 13, "value_size": 20, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # Water + RAM
                _widget("wat_bg", "rect", 16, 676, 380, 188, {"fill": "#13151c", "alpha": 228, "chamfer": 10, "chamfer_corners": "tl_br", "outline": "#7b849b", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 12, "pattern_spacing": 12, "accent_line": "left", "accent_color": "prism"}, 0),
                _widget("wat_hdr", "text", 34, 688, 344, 22, {"text": "LOOP // LEAKSHIELD", "size": 14, "font": "ChakraPetch-Bold", "color": "#c792ff", "letter_spacing": 2}, 1),
                _widget("water_temp", "value", 34, 718, 168, 72, {"source": "water_temp", "label": "NHIỆT NƯỚC", "size": 40, "label_size": 11, "decimals": 1, "color": "#38bdf8", "label_color": "#9ca4b8", "warn": 38, "hot": 42}, 1),
                _widget("pump_rpm", "value", 210, 718, 168, 72, {"source": "pump_rpm", "label": "BƠM", "size": 24, "label_size": 11, "decimals": 0, "color": "#f2f4f8", "label_color": "#9ca4b8", "align": "right"}, 1),
                _widget("leak_pressure", "value", 34, 796, 344, 56, {"source": "leak_pressure", "label": "ÁP SUẤT LEAKSHIELD", "size": 30, "label_size": 11, "decimals": 1, "color": "#c792ff", "label_color": "#9ca4b8"}, 1),
                _widget("ram_bg", "rect", 412, 676, 292, 188, {"fill": "#13151c", "alpha": 228, "chamfer": 10, "chamfer_corners": "tr_bl", "outline": "#747d94", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 12, "pattern_spacing": 12}, 0),
                _widget("ram_hdr", "text", 430, 688, 256, 22, {"text": "MEMORY // DDR5", "size": 14, "font": "ChakraPetch-Bold", "color": "#7dd3fc", "letter_spacing": 2}, 1),
                _widget("ram_used", "value", 430, 718, 128, 72, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 28, "label_size": 11, "decimals": 1, "color": "#f2f4f8", "label_color": "#9ca4b8"}, 1),
                _widget("ram_temp", "value", 564, 718, 122, 72, {"source": "ram_temp", "label": "NHIỆT", "size": 28, "label_size": 11, "decimals": 1, "color": "#c792ff", "label_color": "#9ca4b8", "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("ram_load", "bar", 430, 798, 256, 54, {"source": "ram_load", "label": "TẢI RAM", "decimals": 0, "style": "segments", "segments": 14, "skew": 6, "prism": True, "track": "#222532", "thickness": 12, "label_size": 12, "value_size": 17, "label_font": "ChakraPetch-SemiBold", "label_color": "#a8b0c4"}, 1),
                # Graphs
                _widget("gr_bg", "rect", 16, 880, 688, 136, {"fill": "#13151c", "alpha": 228, "chamfer": 10, "chamfer_corners": "bl", "outline": "#747d94", "border_width": 1, "pattern": "brushed", "pattern_color": "#e2e8f6", "pattern_alpha": 10, "pattern_spacing": 12}, 0),
                _widget("gr_gpu", "graph", 34, 892, 318, 112, {"source": "gpu_temp", "label": "GPU 60s", "color": "#a855f7", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                _widget("gr_cpu", "graph", 368, 892, 318, 112, {"source": "cpu_temp", "label": "CPU 60s", "color": "#38bdf8", "fill_alpha": 65, "line_width": 3, "glow": 3, "seconds": 60, "decimals": 1}, 1),
                # AI Quota
                *_quota_block(16, 1032, 688, 232, **_QUOTA_STYLES["rog_astral_doc"]),
            ],
        },
    )

    # 6) Neon cyberpunk (ngang): cyan/hong, gauge day, graph phat sang
    _add(
        "cyberpunk",
        {
            "name": "Neon Cyberpunk",
            "orient": "landscape",
            "background": {"type": "color", "value": "#070614", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 16, 16, 1248, 64, {"fill": "#0e0c24", "alpha": 235, "radius": 8, "outline": "#ff2bd6", "border_width": 2}, 0),
                _widget("cp_title", "text", 40, 24, 456, 48, {"text": "NIGHT // TELEMETRY", "size": 28, "font": "ChakraPetch-Bold", "color": "#00f5ff"}, 1),
                _widget("cp_date", "clock", 512, 24, 256, 48, {"format": "%d/%m/%Y", "size": 22, "font": "ChakraPetch-SemiBold", "color": "#ff2bd6", "align": "center"}, 1),
                _widget("cp_clock", "clock", 920, 24, 320, 48, {"format": "%H:%M:%S", "size": 40, "font": "ChakraPetch-Bold", "color": "#fcee0a", "align": "right"}, 1),
                # 4 top neon cards
                _widget("c1_bg", "rect", 16, 96, 296, 304, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#00f5ff", "border_width": 2}, 0),
                _widget("g_cpu", "gauge", 40, 112, 248, 208, {"source": "cpu_temp", "label": "CPU TEMP", "min": 0, "max": 100, "thickness": 26, "color": "#00f5ff", "track": "#181838", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("v_cpu_load", "value", 40, 328, 120, 64, {"source": "cpu_load", "label": "TẢI", "size": 32, "label_size": 13, "color": "#00f5ff", "decimals": 0}, 1),
                _widget("v_cpu_pwr", "value", 168, 328, 120, 64, {"source": "cpu_power", "label": "WATT", "size": 32, "label_size": 13, "color": "#fcee0a", "decimals": 0, "align": "right"}, 1),
                _widget("c2_bg", "rect", 328, 96, 296, 304, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#ff2bd6", "border_width": 2}, 0),
                _widget("g_gpu", "gauge", 352, 112, 248, 208, {"source": "gpu_temp", "label": "GPU TEMP", "min": 0, "max": 100, "thickness": 26, "color": "#ff2bd6", "track": "#281430", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("v_gpu_load", "value", 352, 328, 120, 64, {"source": "gpu_load", "label": "TẢI", "size": 32, "label_size": 13, "color": "#ff2bd6", "decimals": 0}, 1),
                _widget("v_gpu_vram", "value", 480, 328, 120, 64, {"source": "gpu_vram", "label": "VRAM", "size": 32, "label_size": 13, "color": "#00f5ff", "decimals": 0, "align": "right"}, 1),
                _widget("c3_bg", "rect", 640, 96, 296, 304, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#00f5ff", "border_width": 2}, 0),
                _widget("g_ram", "gauge", 664, 112, 248, 208, {"source": "ram_load", "label": "RAM", "min": 0, "max": 100, "thickness": 26, "color": "#fcee0a", "track": "#242230", "decimals": 0}, 1),
                _widget("v_ram_used", "value", 664, 328, 128, 64, {"source": "ram_used_gb", "label": "ĐÃ DÙNG", "size": 28, "label_size": 13, "color": "#f4f7fc", "decimals": 1}, 1),
                _widget("v_ram_tmp", "value", 800, 328, 112, 64, {"source": "ram_temp", "label": "NHIỆT", "size": 28, "label_size": 13, "color": "#00f5ff", "decimals": 1, "align": "right"}, 1),
                _widget("c4_bg", "rect", 952, 96, 312, 304, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#ff2bd6", "border_width": 2}, 0),
                _widget("v_fps", "value", 976, 112, 264, 96, {"source": "fps", "label": "FPS", "size": 64, "label_size": 14, "color": "#fcee0a", "decimals": 0}, 1),
                _widget("v_water", "value", 976, 216, 128, 80, {"source": "water_temp", "label": "NƯỚC", "size": 40, "label_size": 13, "color": "#00f5ff", "decimals": 1, "warn": 38, "hot": 42}, 1),
                _widget("v_flow", "value", 1112, 216, 128, 80, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 32, "label_size": 13, "color": "#ff2bd6", "decimals": 1, "align": "right"}, 1),
                _widget("v_pump", "value", 976, 312, 264, 72, {"source": "pump_rpm", "label": "BƠM", "size": 36, "label_size": 13, "color": "#00f5ff", "decimals": 0}, 1),
                # Bottom glowing graphs + neon quota
                _widget("b1_bg", "rect", 16, 416, 336, 288, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#00f5ff", "border_width": 2}, 0),
                _widget("gr_cpu", "graph", 32, 432, 304, 256, {"source": "cpu_temp", "label": "CPU TEMP 60s", "color": "#00f5ff", "fill_alpha": 65, "line_width": 4, "glow": 6, "seconds": 60, "decimals": 1, "value_size": 24}, 1),
                _widget("b2_bg", "rect", 368, 416, 336, 288, {"fill": "#0e0c24", "alpha": 235, "radius": 12, "outline": "#ff2bd6", "border_width": 2}, 0),
                _widget("gr_gpu", "graph", 384, 432, 304, 256, {"source": "gpu_temp", "label": "GPU TEMP 60s", "color": "#ff2bd6", "fill_alpha": 65, "line_width": 4, "glow": 6, "seconds": 60, "decimals": 1, "value_size": 24}, 1),
                *_quota_block(720, 416, 544, 288, **_QUOTA_STYLES["cyberpunk"]),
            ],
        },
    )

    # 7) Toi gian dong ho (ngang): gio to giua man, ngay, 3 so he thong + dai 5 nguon AI tuan
    _add(
        "toigian",
        {
            "name": "Tối giản đồng hồ",
            "orient": "landscape",
            "background": {"type": "color", "value": "#090b10", "fit": "cover"},
            "widgets": [
                _widget("clk_main", "clock", 160, 44, 960, 224, {"format": "%H:%M", "size": 200, "font": "ChakraPetch-Bold", "color": "#f8fafc", "align": "center", "valign": "middle"}, 1),
                _widget("clk_date", "clock", 320, 276, 640, 48, {"format": "%A, %d/%m/%Y", "size": 30, "font": "BeVietnamPro-SemiBold", "color": "#8b9bb4", "align": "center", "valign": "middle"}, 1),
                _widget("divider", "rect", 160, 340, 960, 2, {"fill": "#252e3f", "alpha": 255, "radius": 1, "outline": "", "border_width": 0}, 0),
                _widget("c1_bg", "rect", 48, 364, 376, 144, {"fill": "#11151f", "alpha": 225, "radius": 16, "outline": "#222a3a", "border_width": 1}, 0),
                _widget("m_cpu", "value", 64, 380, 344, 112, {"source": "cpu_temp", "label": "CPU", "size": 56, "label_size": 16, "decimals": 1, "color": "#f8fafc", "align": "center", "warn": 80, "hot": 90}, 1),
                _widget("c2_bg", "rect", 452, 364, 376, 144, {"fill": "#11151f", "alpha": 225, "radius": 16, "outline": "#222a3a", "border_width": 1}, 0),
                _widget("m_gpu", "value", 468, 380, 344, 112, {"source": "gpu_temp", "label": "GPU", "size": 56, "label_size": 16, "decimals": 1, "color": "#f8fafc", "align": "center", "warn": 75, "hot": 83}, 1),
                _widget("c3_bg", "rect", 856, 364, 376, 144, {"fill": "#11151f", "alpha": 225, "radius": 16, "outline": "#222a3a", "border_width": 1}, 0),
                _widget("m_water", "value", 872, 380, 344, 112, {"source": "water_temp", "label": "NƯỚC", "size": 56, "label_size": 16, "decimals": 1, "color": "#38bdf8", "align": "center", "warn": 38, "hot": 42}, 1),
                *_quota_weekly_block(
                    48,
                    532,
                    1184,
                    144,
                    bg_id="q_bg",
                    rect_props={"fill": "#11151f", "alpha": 225, "radius": 16, "outline": "#222a3a", "border_width": 1},
                    title="AI QUOTA · TUẦN",
                    title_color="#8b9bb4",
                    track="#1c222f",
                ),
            ],
        },
    )

    # 8) Tan nuoc (ngang): nhiet nuoc, luu luong, bom RPM/%, 7 quat (ten theo mb_fan), delta nuoc-CPU
    _add(
        "tannuoc",
        {
            "name": "Tản nước",
            "orient": "landscape",
            "background": {"type": "color", "value": "#040b12", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 16, 16, 1248, 64, {"fill": "#091826", "alpha": 235, "radius": 12, "outline": "#164e63", "border_width": 1}, 0),
                _widget("w_title", "text", 40, 24, 480, 48, {"text": "TẢN NHIỆT NƯỚC · CUSTOM LOOP", "size": 25, "font": "ChakraPetch-Bold", "color": "#22d3ee"}, 1),
                _widget("w_cpu", "value", 560, 24, 184, 48, {"source": "cpu_temp", "label": "CPU", "size": 26, "label_size": 11, "decimals": 1, "color": "#e0f2fe", "warn": 80, "hot": 90}, 1),
                _widget("w_gpu", "value", 760, 24, 184, 48, {"source": "gpu_temp", "label": "GPU", "size": 26, "label_size": 11, "decimals": 1, "color": "#e0f2fe", "warn": 75, "hot": 83}, 1),
                _widget("w_clk", "clock", 1040, 24, 200, 48, {"format": "%H:%M", "size": 38, "font": "ChakraPetch-Bold", "color": "#bae6fd", "align": "right"}, 1),
                # Water temp + delta
                _widget("wat_bg", "rect", 16, 96, 368, 280, {"fill": "#091826", "alpha": 235, "radius": 14, "outline": "#22d3ee", "border_width": 2}, 0),
                _widget("g_water", "gauge", 32, 112, 208, 208, {"source": "water_temp", "label": "NƯỚC", "min": 20, "max": 50, "thickness": 22, "color": "#22d3ee", "track": "#102a3c", "warn": 38, "hot": 42, "decimals": 1}, 1),
                _widget("v_water", "value", 248, 120, 120, 96, {"source": "water_temp", "label": "HIỆN TẠI", "size": 42, "label_size": 13, "decimals": 1, "color": "#22d3ee", "warn": 38, "hot": 42, "align": "right"}, 1),
                _widget("v_delta", "value", 248, 224, 120, 96, {"source": "water_delta", "label": "DELTA CPU", "size": 40, "label_size": 13, "decimals": 1, "color": "#38bdf8", "warn": 35, "hot": 45, "align": "right"}, 1),
                _widget("wat_sub", "text", 32, 336, 336, 24, {"text": "Chênh lệch nhiệt độ CPU - Nước", "size": 14, "color": "#7dd3fc", "align": "center"}, 1),
                # Flow + Pump
                _widget("fp_bg", "rect", 400, 96, 448, 280, {"fill": "#091826", "alpha": 235, "radius": 14, "outline": "#164e63", "border_width": 1}, 0),
                _widget("v_flow", "value", 424, 112, 192, 128, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 48, "label_size": 15, "decimals": 1, "color": "#34d399"}, 1),
                _widget("v_pump_rpm", "value", 632, 112, 192, 128, {"source": "pump_rpm", "label": "TỐC ĐỘ BƠM", "size": 44, "label_size": 15, "decimals": 0, "color": "#22d3ee", "align": "right"}, 1),
                _widget("b_pump_pwm", "bar", 424, 256, 400, 56, {"source": "pump_pwm", "label": "CÔNG SUẤT BƠM (PWM)", "decimals": 0, "color": "#22d3ee", "track": "#102a3c", "thickness": 14, "label_size": 14, "value_size": 22}, 1),
                _widget("b_delta", "bar", 424, 320, 400, 48, {"source": "water_delta", "label": "DELTA CPU–NƯỚC", "min": 0, "max": 60, "decimals": 1, "color": "#38bdf8", "track": "#102a3c", "thickness": 12, "label_size": 13, "value_size": 20, "warn": 35, "hot": 45}, 1),
                # Water temp graph
                _widget("gr_bg", "rect", 864, 96, 400, 280, {"fill": "#091826", "alpha": 235, "radius": 14, "outline": "#164e63", "border_width": 1}, 0),
                _widget("gr_water", "graph", 880, 112, 368, 248, {"source": "water_temp", "label": "NHIỆT ĐỘ NƯỚC 60s", "color": "#22d3ee", "fill_alpha": 65, "line_width": 3, "seconds": 60, "decimals": 1, "value_size": 22}, 1),
                # 7 fans (ten dong theo mb_fan khi label="")
                _widget("fans_bg", "rect", 16, 392, 1248, 312, {"fill": "#091826", "alpha": 235, "radius": 14, "outline": "#164e63", "border_width": 1}, 0),
                _widget("fans_hdr", "text", 40, 408, 480, 28, {"text": "7 KÊNH QUẠT HỆ THỐNG", "size": 18, "font": "ChakraPetch-Bold", "color": "#7dd3fc"}, 1),
                _widget("fan0", "value", 40, 448, 288, 64, {"source": "fan_0", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan0_pwm", "bar", 40, 520, 288, 40, {"source": "fan_0_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan1", "value", 344, 448, 288, 64, {"source": "fan_1", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan1_pwm", "bar", 344, 520, 288, 40, {"source": "fan_1_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan2", "value", 648, 448, 288, 64, {"source": "fan_2", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan2_pwm", "bar", 648, 520, 288, 40, {"source": "fan_2_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan3", "value", 952, 448, 288, 64, {"source": "fan_3", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan3_pwm", "bar", 952, 520, 288, 40, {"source": "fan_3_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan4", "value", 40, 576, 288, 64, {"source": "fan_4", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan4_pwm", "bar", 40, 648, 288, 40, {"source": "fan_4_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan5", "value", 344, 576, 288, 64, {"source": "fan_5", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan5_pwm", "bar", 344, 648, 288, 40, {"source": "fan_5_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("fan6", "value", 648, 576, 288, 64, {"source": "fan_6", "label": "", "size": 40, "label_size": 15, "decimals": 0, "color": "#e0f2fe"}, 1),
                _widget("fan6_pwm", "bar", 648, 648, 288, 40, {"source": "fan_6_pwm", "label": "PWM", "decimals": 0, "color": "#38bdf8", "track": "#102a3c", "thickness": 10, "label_size": 12, "value_size": 16}, 1),
                _widget("ram_t_sum", "value", 952, 576, 288, 112, {"source": "ram_temp", "label": "NHIỆT RAM CAO NHẤT", "size": 48, "label_size": 14, "decimals": 1, "color": "#7dd3fc", "warn": 55, "hot": 70}, 1),
            ],
        },
    )

    # 9) AI quota (ngang): ca man danh cho 5 nguon quota, 5 the can doi
    _add(
        "ai_quota",
        {
            "name": "AI Quota",
            "orient": "landscape",
            "background": {"type": "color", "value": "#080c14", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 16, 16, 1248, 64, {"fill": "#101726", "alpha": 235, "radius": 12, "outline": "#25334d", "border_width": 1}, 0),
                _widget("ai_title", "text", 40, 24, 380, 48, {"text": "AI QUOTA · CÒN LẠI", "size": 28, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("ai_legend", "text", 436, 24, 540, 48, {"text": ">50% Ổn  ·  20–50% Vàng  ·  <20% Đỏ", "size": 16, "color": "#94a3b8", "align": "center"}, 1),
                _widget("ai_clk", "clock", 1040, 24, 200, 48, {"format": "%H:%M", "size": 38, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                *_ai_quota_cards(16, 96, 1248, 608),
            ],
        },
    )

    # 10) Mang & o dia (ngang): toc do len/xuong graph 60s, doc/ghi dia, nhiet 4 SSD
    _add(
        "mang_odia",
        {
            "name": "Mạng & Ổ đĩa",
            "orient": "landscape",
            "background": {"type": "color", "value": "#090a0d", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 16, 16, 1248, 64, {"fill": "#12151c", "alpha": 235, "radius": 12, "outline": "#2b3140", "border_width": 1}, 0),
                _widget("io_title", "text", 40, 24, 480, 48, {"text": "MẠNG & Ổ ĐĨA · I/O MONITOR", "size": 25, "font": "ChakraPetch-Bold", "color": "#f59e0b"}, 1),
                _widget("io_max_ssd", "value", 520, 24, 240, 48, {"source": "disk_temp", "label": "SSD CAO NHẤT", "size": 26, "label_size": 11, "decimals": 0, "warn": 60, "hot": 70, "align": "center"}, 1),
                _widget("io_clk", "clock", 1040, 24, 200, 48, {"format": "%H:%M:%S", "size": 36, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "right"}, 1),
                # Network RX & TX
                _widget("rx_bg", "rect", 16, 96, 616, 288, {"fill": "#12151c", "alpha": 235, "radius": 14, "outline": "#10b981", "border_width": 1}, 0),
                _widget("v_rx", "value", 40, 112, 240, 112, {"source": "net_rx", "label": "TẢI XUỐNG (RX)", "size": 48, "label_size": 15, "decimals": 2, "color": "#10b981"}, 1),
                _widget("rx_note", "text", 40, 256, 240, 104, {"text": "Băng thông nhận\n60 giây gần nhất", "size": 16, "color": "#6b7a90", "valign": "middle"}, 1),
                _widget("gr_rx", "graph", 296, 112, 320, 256, {"source": "net_rx", "label": "MẠNG NHẬN 60s", "color": "#10b981", "fill_alpha": 65, "line_width": 3, "seconds": 60, "decimals": 2, "show_value": False}, 1),
                _widget("tx_bg", "rect", 648, 96, 616, 288, {"fill": "#12151c", "alpha": 235, "radius": 14, "outline": "#38bdf8", "border_width": 1}, 0),
                _widget("v_tx", "value", 672, 112, 240, 112, {"source": "net_tx", "label": "TẢI LÊN (TX)", "size": 48, "label_size": 15, "decimals": 2, "color": "#38bdf8"}, 1),
                _widget("tx_note", "text", 672, 256, 240, 104, {"text": "Băng thông gửi\n60 giây gần nhất", "size": 16, "color": "#6b7a90", "valign": "middle"}, 1),
                _widget("gr_tx", "graph", 928, 112, 320, 256, {"source": "net_tx", "label": "MẠNG GỬI 60s", "color": "#38bdf8", "fill_alpha": 65, "line_width": 3, "seconds": 60, "decimals": 2, "show_value": False}, 1),
                # Disk I/O
                _widget("dio_bg", "rect", 16, 400, 568, 304, {"fill": "#12151c", "alpha": 235, "radius": 14, "outline": "#f59e0b", "border_width": 1}, 0),
                _widget("v_dr", "value", 40, 416, 256, 104, {"source": "disk_read", "label": "ĐỌC Ổ ĐĨA", "size": 44, "label_size": 15, "decimals": 1, "color": "#f59e0b"}, 1),
                _widget("v_dw", "value", 304, 416, 256, 104, {"source": "disk_write", "label": "GHI Ổ ĐĨA", "size": 44, "label_size": 15, "decimals": 1, "color": "#f97316", "align": "right"}, 1),
                _widget("gr_dr", "graph", 40, 536, 256, 152, {"source": "disk_read", "label": "ĐỌC 60s", "color": "#f59e0b", "fill_alpha": 60, "line_width": 3, "seconds": 60, "decimals": 1, "show_value": False}, 1),
                _widget("gr_dw", "graph", 304, 536, 256, 152, {"source": "disk_write", "label": "GHI 60s", "color": "#f97316", "fill_alpha": 60, "line_width": 3, "seconds": 60, "decimals": 1, "show_value": False}, 1),
                # 4 SSD temps
                _widget("ssd_bg", "rect", 600, 400, 664, 304, {"fill": "#12151c", "alpha": 235, "radius": 14, "outline": "#2b3140", "border_width": 1}, 0),
                _widget("ssd_hdr", "text", 624, 416, 400, 28, {"text": "NHIỆT ĐỘ 4 Ổ SSD NVME", "size": 18, "font": "ChakraPetch-Bold", "color": "#cbd5e1"}, 1),
                _widget("s0_v", "value", 624, 456, 296, 72, {"source": "disk_0_temp", "label": "", "size": 44, "label_size": 14, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("s0_b", "bar", 624, 536, 296, 24, {"source": "disk_0_temp", "min": 20, "max": 85, "show_label": False, "show_value": False, "color": "#f59e0b", "warn": 60, "hot": 70, "thickness": 14}, 1),
                _widget("s1_v", "value", 944, 456, 296, 72, {"source": "disk_1_temp", "label": "", "size": 44, "label_size": 14, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("s1_b", "bar", 944, 536, 296, 24, {"source": "disk_1_temp", "min": 20, "max": 85, "show_label": False, "show_value": False, "color": "#f59e0b", "warn": 60, "hot": 70, "thickness": 14}, 1),
                _widget("s2_v", "value", 624, 576, 296, 72, {"source": "disk_2_temp", "label": "", "size": 44, "label_size": 14, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("s2_b", "bar", 624, 656, 296, 24, {"source": "disk_2_temp", "min": 20, "max": 85, "show_label": False, "show_value": False, "color": "#f59e0b", "warn": 60, "hot": 70, "thickness": 14}, 1),
                _widget("s3_v", "value", 944, 576, 296, 72, {"source": "disk_3_temp", "label": "", "size": 44, "label_size": 14, "decimals": 0, "warn": 60, "hot": 70}, 1),
                _widget("s3_b", "bar", 944, 656, 296, 24, {"source": "disk_3_temp", "min": 20, "max": 85, "show_label": False, "show_value": False, "color": "#f59e0b", "warn": 60, "hot": 70, "thickness": 14}, 1),
            ],
        },
    )

    # 11) HUD game (ngang, nen video bg_rog.h264): FPS cuc lon, GPU tai/nhiet, CPU, VRAM, it chu
    _add(
        "hud_game",
        {
            "name": "HUD Game",
            "orient": "landscape",
            "background": {"type": "video", "value": DEFAULT_VIDEO_NAME, "fit": "cover"},
            "widgets": [
                _widget("fps_bg", "rect", 24, 24, 384, 200, {"fill": "#070a10", "alpha": 190, "chamfer": 16, "outline": "#22c55e", "border_width": 2}, 0),
                _widget("hud_fps", "value", 40, 32, 352, 184, {"source": "fps", "label": "FPS", "size": 144, "label_size": 18, "decimals": 0, "color": "#22c55e", "align": "center"}, 1),
                _widget("clk_bg", "rect", 1008, 24, 248, 88, {"fill": "#070a10", "alpha": 190, "chamfer": 12, "outline": "#3e495e", "border_width": 1}, 0),
                _widget("hud_clk", "clock", 1024, 32, 216, 72, {"format": "%H:%M", "size": 56, "font": "ChakraPetch-Bold", "color": "#f4f7fc", "align": "center"}, 1),
                # Bottom tactical strip (center left open for video)
                _widget("p1_bg", "rect", 24, 528, 296, 168, {"fill": "#070a10", "alpha": 195, "chamfer": 14, "outline": "#00e5ff", "border_width": 1}, 0),
                _widget("hud_gpu_t", "value", 40, 544, 264, 136, {"source": "gpu_temp", "label": "GPU", "size": 72, "label_size": 16, "decimals": 1, "color": "#00e5ff", "warn": 75, "hot": 83, "align": "center"}, 1),
                _widget("p2_bg", "rect", 336, 528, 296, 168, {"fill": "#070a10", "alpha": 195, "chamfer": 14, "outline": "#00e5ff", "border_width": 1}, 0),
                _widget("hud_gpu_l", "value", 352, 544, 264, 96, {"source": "gpu_load", "label": "GPU LOAD", "size": 56, "label_size": 14, "decimals": 0, "color": "#f4f7fc", "align": "center"}, 1),
                _widget("hud_gpu_lb", "bar", 352, 648, 264, 24, {"source": "gpu_load", "show_label": False, "show_value": False, "color": "#00e5ff", "track": "#1a2230", "thickness": 14}, 1),
                _widget("p3_bg", "rect", 648, 528, 296, 168, {"fill": "#070a10", "alpha": 195, "chamfer": 14, "outline": "#a855f7", "border_width": 1}, 0),
                _widget("hud_vram", "value", 664, 544, 264, 96, {"source": "gpu_vram", "label": "VRAM", "size": 56, "label_size": 14, "decimals": 0, "color": "#c084fc", "align": "center"}, 1),
                _widget("hud_vram_b", "bar", 664, 648, 264, 24, {"source": "gpu_vram", "show_label": False, "show_value": False, "color": "#a855f7", "track": "#1a2230", "thickness": 14}, 1),
                _widget("p4_bg", "rect", 960, 528, 296, 168, {"fill": "#070a10", "alpha": 195, "chamfer": 14, "outline": "#f59e0b", "border_width": 1}, 0),
                _widget("hud_cpu_t", "value", 976, 544, 264, 96, {"source": "cpu_temp", "label": "CPU", "size": 56, "label_size": 14, "decimals": 1, "color": "#fbbf24", "warn": 80, "hot": 90, "align": "center"}, 1),
                _widget("hud_cpu_lb", "bar", 976, 648, 264, 24, {"source": "cpu_load", "show_label": False, "show_value": False, "color": "#f59e0b", "track": "#1a2230", "thickness": 14}, 1),
            ],
        },
    )

    # 12) Doc tong quan 2 (doc 720x1280): cot gauge xep doc, quota 5h/tuan o day
    _add(
        "doc_tongquan2",
        {
            "name": "Dọc tổng quan 2",
            "orient": "portrait",
            "background": {"type": "color", "value": "#060912", "fit": "cover"},
            "widgets": [
                _widget("hdr_bg", "rect", 24, 24, 672, 96, {"fill": "#0d1322", "alpha": 235, "radius": 14, "outline": "#253452", "border_width": 1}, 0),
                _widget("d2_clk", "clock", 48, 32, 320, 80, {"format": "%H:%M", "size": 60, "font": "ChakraPetch-Bold", "color": "#f4f7fc"}, 1),
                _widget("d2_date", "clock", 400, 48, 272, 48, {"format": "%d/%m/%Y", "size": 24, "font": "BeVietnamPro-SemiBold", "color": "#818cf8", "align": "right"}, 1),
                # Row 1: CPU
                _widget("r1_bg", "rect", 24, 136, 672, 200, {"fill": "#0d1322", "alpha": 235, "radius": 16, "outline": "#38bdf8", "border_width": 1}, 0),
                _widget("d2_g_cpu", "gauge", 40, 152, 168, 168, {"source": "cpu_temp", "label": "CPU", "min": 0, "max": 100, "thickness": 18, "color": "#38bdf8", "track": "#172238", "warn": 80, "hot": 90, "decimals": 1}, 1),
                _widget("d2_cpu_t", "value", 224, 152, 216, 96, {"source": "cpu_temp", "label": "NHIỆT ĐỘ CPU", "size": 52, "label_size": 14, "decimals": 1, "warn": 80, "hot": 90}, 1),
                _widget("d2_cpu_p", "value", 456, 152, 216, 96, {"source": "cpu_power", "label": "CÔNG SUẤT", "size": 44, "label_size": 14, "decimals": 1, "align": "right"}, 1),
                _widget("d2_cpu_l", "bar", 224, 264, 448, 56, {"source": "cpu_load", "label": "TẢI CPU", "decimals": 1, "color": "#38bdf8", "track": "#172238", "thickness": 14, "label_size": 14, "value_size": 22}, 1),
                # Row 2: GPU
                _widget("r2_bg", "rect", 24, 352, 672, 200, {"fill": "#0d1322", "alpha": 235, "radius": 16, "outline": "#818cf8", "border_width": 1}, 0),
                _widget("d2_g_gpu", "gauge", 40, 368, 168, 168, {"source": "gpu_temp", "label": "GPU", "min": 0, "max": 100, "thickness": 18, "color": "#818cf8", "track": "#1b1e38", "warn": 75, "hot": 83, "decimals": 1}, 1),
                _widget("d2_gpu_t", "value", 224, 368, 216, 96, {"source": "gpu_temp", "label": "NHIỆT ĐỘ GPU", "size": 52, "label_size": 14, "decimals": 1, "warn": 75, "hot": 83}, 1),
                _widget("d2_gpu_p", "value", 456, 368, 216, 96, {"source": "gpu_power", "label": "CÔNG SUẤT", "size": 44, "label_size": 14, "decimals": 1, "align": "right"}, 1),
                _widget("d2_gpu_l", "bar", 224, 480, 216, 56, {"source": "gpu_load", "label": "TẢI GPU", "decimals": 1, "color": "#818cf8", "track": "#1b1e38", "thickness": 14, "label_size": 14, "value_size": 20}, 1),
                _widget("d2_gpu_v", "bar", 456, 480, 216, 56, {"source": "gpu_vram", "label": "VRAM", "decimals": 0, "color": "#a855f7", "track": "#1b1e38", "thickness": 14, "label_size": 14, "value_size": 20}, 1),
                # Row 3: RAM
                _widget("r3_bg", "rect", 24, 568, 672, 200, {"fill": "#0d1322", "alpha": 235, "radius": 16, "outline": "#34d399", "border_width": 1}, 0),
                _widget("d2_g_ram", "gauge", 40, 584, 168, 168, {"source": "ram_load", "label": "RAM", "min": 0, "max": 100, "thickness": 18, "color": "#34d399", "track": "#132a28", "decimals": 0}, 1),
                _widget("d2_ram_u", "value", 224, 584, 216, 96, {"source": "ram_used_gb", "label": "RAM ĐÃ DÙNG", "size": 46, "label_size": 14, "decimals": 1}, 1),
                _widget("d2_ram_t", "value", 456, 584, 216, 96, {"source": "ram_temp", "label": "NHIỆT RAM", "size": 46, "label_size": 14, "decimals": 1, "warn": 55, "hot": 70, "align": "right"}, 1),
                _widget("d2_ram_t1", "value", 224, 696, 216, 56, {"source": "ram_temp_1", "label": "Thanh 1", "size": 26, "label_size": 12, "decimals": 1}, 1),
                _widget("d2_ram_t2", "value", 456, 696, 216, 56, {"source": "ram_temp_2", "label": "Thanh 2", "size": 26, "label_size": 12, "decimals": 1, "align": "right"}, 1),
                # Row 4: Water
                _widget("r4_bg", "rect", 24, 784, 672, 184, {"fill": "#0d1322", "alpha": 235, "radius": 16, "outline": "#22d3ee", "border_width": 1}, 0),
                _widget("d2_g_wat", "gauge", 40, 800, 152, 152, {"source": "water_temp", "label": "NƯỚC", "min": 20, "max": 50, "thickness": 16, "color": "#22d3ee", "track": "#122b38", "warn": 38, "hot": 42, "decimals": 1}, 1),
                _widget("d2_wat_f", "value", 216, 800, 216, 72, {"source": "water_flow", "label": "LƯU LƯỢNG", "size": 36, "label_size": 13, "decimals": 1, "color": "#34d399"}, 1),
                _widget("d2_pump", "value", 448, 800, 224, 72, {"source": "pump_rpm", "label": "BƠM", "size": 36, "label_size": 13, "decimals": 0, "color": "#22d3ee", "align": "right"}, 1),
                _widget("d2_delta", "value", 216, 880, 216, 72, {"source": "water_delta", "label": "DELTA CPU–NƯỚC", "size": 32, "label_size": 12, "decimals": 1, "color": "#38bdf8"}, 1),
                _widget("d2_ssd", "value", 448, 880, 224, 72, {"source": "disk_temp", "label": "SSD CAO NHẤT", "size": 32, "label_size": 12, "decimals": 0, "warn": 60, "hot": 70, "align": "right"}, 1),
                # Bottom Quota 5h/tuan
                *_quota_block(24, 984, 672, 272, **_QUOTA_STYLES["doc_tongquan2"]),
            ],
        },
    )

    # 13) Doc toi gian (doc 720x1280): dong ho lon, 3 so lon + dai 5 nguon AI tuan
    _add(
        "doc_toigian",
        {
            "name": "Dọc tối giản",
            "orient": "portrait",
            "background": {"type": "color", "value": "#0a0a0c", "fit": "cover"},
            "widgets": [
                _widget("dt_clk", "clock", 48, 48, 624, 184, {"format": "%H:%M", "size": 180, "font": "ChakraPetch-Bold", "color": "#fafafa", "align": "center"}, 1),
                _widget("dt_date", "clock", 48, 240, 624, 48, {"format": "%A, %d/%m/%Y", "size": 28, "font": "BeVietnamPro-SemiBold", "color": "#8892a4", "align": "center"}, 1),
                _widget("dt_div", "rect", 160, 308, 400, 2, {"fill": "#272a34", "alpha": 255, "radius": 1, "outline": "", "border_width": 0}, 0),
                _widget("c1_bg", "rect", 48, 336, 624, 168, {"fill": "#12141a", "alpha": 235, "radius": 20, "outline": "#232836", "border_width": 1}, 0),
                _widget("dt_cpu", "value", 80, 356, 360, 128, {"source": "cpu_temp", "label": "CPU", "size": 92, "label_size": 20, "decimals": 1, "color": "#f8fafc", "warn": 80, "hot": 90}, 1),
                _widget("dt_cpu_l", "value", 464, 372, 176, 96, {"source": "cpu_load", "label": "TẢI", "size": 42, "label_size": 16, "decimals": 0, "color": "#94a3b8", "align": "right"}, 1),
                _widget("c2_bg", "rect", 48, 524, 624, 168, {"fill": "#12141a", "alpha": 235, "radius": 20, "outline": "#232836", "border_width": 1}, 0),
                _widget("dt_gpu", "value", 80, 544, 360, 128, {"source": "gpu_temp", "label": "GPU", "size": 92, "label_size": 20, "decimals": 1, "color": "#f8fafc", "warn": 75, "hot": 83}, 1),
                _widget("dt_gpu_l", "value", 464, 560, 176, 96, {"source": "gpu_load", "label": "TẢI", "size": 42, "label_size": 16, "decimals": 0, "color": "#94a3b8", "align": "right"}, 1),
                _widget("c3_bg", "rect", 48, 712, 624, 152, {"fill": "#12141a", "alpha": 235, "radius": 20, "outline": "#232836", "border_width": 1}, 0),
                _widget("dt_wat", "value", 80, 728, 360, 120, {"source": "water_temp", "label": "NƯỚC", "size": 88, "label_size": 20, "decimals": 1, "color": "#38bdf8", "warn": 38, "hot": 42}, 1),
                _widget("dt_pump", "value", 456, 744, 184, 92, {"source": "pump_rpm", "label": "BƠM", "size": 36, "label_size": 16, "decimals": 0, "color": "#94a3b8", "align": "right"}, 1),
                *_quota_weekly_block(
                    48,
                    888,
                    624,
                    344,
                    bg_id="q_bg",
                    rect_props={"fill": "#12141a", "alpha": 235, "radius": 20, "outline": "#232836", "border_width": 1},
                    title="AI QUOTA · TUẦN",
                    title_color="#8892a4",
                    track="#1c222f",
                ),
            ],
        },
    )

    return out


def default_layouts() -> OrderedDict[str, dict[str, Any]]:
    return copy.deepcopy(_layout_templates())


def templates() -> list[dict[str, Any]]:
    """Danh sach mau co san (khong phu thuoc cau hinh nguoi dung)."""
    out = []
    for tid, layout in _layout_templates().items():
        out.append(
            {
                "id": tid,
                "name": layout.get("name", tid),
                "orient": layout.get("orient", "landscape"),
                "layout": layout,
            }
        )
    return out


def _new_layout_id(layouts: dict[str, Any]) -> str:
    for _ in range(100):
        cand = "layout_" + uuid.uuid4().hex[:8]
        if cand not in layouts:
            return cand
    return "layout_" + uuid.uuid4().hex


# Dinh nghia nhom widget quota ban rev 3 cua 16 template de so khop khi nang cap layout da sua.
_REV3_QUOTA_GROUPS_JSON = '{"goc":[{"id":"quota_bg","type":"rect","x":16,"y":528,"w":1248,"h":176,"z":0,"props":{"alpha":212,"radius":14}},{"id":"quota_title","type":"text","x":32,"y":536,"w":240,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"qc_lbl","type":"text","x":32,"y":560,"w":384,"h":24,"z":1,"props":{"text":"CLAUDE","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_claude_5h","type":"bar","x":32,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_claude_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":32,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qg_lbl","type":"text","x":448,"y":560,"w":384,"h":24,"z":1,"props":{"text":"GEMINI","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_gemini_5h","type":"bar","x":448,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":448,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qo_lbl","type":"text","x":864,"y":560,"w":384,"h":24,"z":1,"props":{"text":"OPENCODE","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_opencode_5h","type":"bar","x":864,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":864,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}}],"tongquan":[{"id":"quota_bg","type":"rect","x":832,"y":544,"w":432,"h":160,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_claude_5h","type":"bar","x":848,"y":560,"w":192,"h":40,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":1056,"y":560,"w":192,"h":40,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":848,"y":608,"w":192,"h":40,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":1056,"y":608,"w":192,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":848,"y":656,"w":192,"h":40,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1056,"y":656,"w":192,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}}],"game":[{"id":"quota_bg","type":"rect","x":32,"y":496,"w":496,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_title","type":"text","x":48,"y":504,"w":240,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":14,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":536,"w":224,"h":48,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":288,"y":536,"w":224,"h":48,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":48,"y":592,"w":224,"h":48,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":288,"y":592,"w":224,"h":48,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":48,"y":648,"w":224,"h":48,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":288,"y":648,"w":224,"h":48,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}}],"doc":[{"id":"quota_bg","type":"rect","x":24,"y":1048,"w":672,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_title","type":"text","x":48,"y":1056,"w":260,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"qc_lbl","type":"text","x":48,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"CLAUDE","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_claude_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":48,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qg_lbl","type":"text","x":264,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"GEMINI","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_gemini_5h","type":"bar","x":264,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":264,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qo_lbl","type":"text","x":480,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"OPENCODE","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}}],"rog":[{"id":"quota_bg","type":"rect","x":728,"y":460,"w":536,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":748,"y":472,"w":340,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":748,"y":504,"w":240,"h":58,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_claude_tuan","type":"bar","x":1004,"y":504,"w":240,"h":58,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_gemini_5h","type":"bar","x":748,"y":568,"w":240,"h":58,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_gemini_tuan","type":"bar","x":1004,"y":568,"w":240,"h":58,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_opencode_5h","type":"bar","x":748,"y":632,"w":240,"h":58,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_opencode_tuan","type":"bar","x":1004,"y":632,"w":240,"h":58,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}}],"rog_strix":[{"id":"quota_bg","type":"rect","x":532,"y":476,"w":732,"h":228,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"left"}},{"id":"q_hdr","type":"text","x":554,"y":490,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":554,"y":522,"w":218,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":554,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_claude_tuan","type":"bar","x":554,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qg_lbl","type":"text","x":791,"y":522,"w":218,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":791,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_gemini_tuan","type":"bar","x":791,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qo_lbl","type":"text","x":1028,"y":522,"w":218,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1028,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1028,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}}],"rog_strix_doc":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}}],"rog_glacial":[{"id":"quota_bg","type":"rect","x":496,"y":484,"w":768,"h":220,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"left","accent_color":"#e30019"}},{"id":"q_hdr","type":"text","x":518,"y":496,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":518,"y":526,"w":232,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":518,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_claude_tuan","type":"bar","x":518,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qg_lbl","type":"text","x":766,"y":526,"w":232,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":766,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_gemini_tuan","type":"bar","x":766,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qo_lbl","type":"text","x":1014,"y":526,"w":232,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1014,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_opencode_tuan","type":"bar","x":1014,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}}],"rog_glacial_doc":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"bottom","accent_color":"#3fb6e8"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}}],"rog_astral":[{"id":"quota_bg","type":"rect","x":512,"y":484,"w":752,"h":220,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":534,"y":496,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":534,"y":526,"w":224,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":534,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_claude_tuan","type":"bar","x":534,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qg_lbl","type":"text","x":776,"y":526,"w":224,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":776,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_gemini_tuan","type":"bar","x":776,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qo_lbl","type":"text","x":1018,"y":526,"w":224,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1018,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_opencode_tuan","type":"bar","x":1018,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}}],"rog_astral_doc":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}}],"cyberpunk":[{"id":"b3_bg","type":"rect","x":880,"y":416,"w":384,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#fcee0a","border_width":2}},{"id":"q_hdr","type":"text","x":896,"y":432,"w":352,"h":28,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#fcee0a"}},{"id":"quota_claude_5h","type":"bar","x":896,"y":472,"w":168,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":1080,"y":472,"w":168,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":896,"y":544,"w":168,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":1080,"y":544,"w":168,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":896,"y":616,"w":168,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1080,"y":616,"w":168,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}}],"toigian":[{"id":"c4_bg","type":"rect","x":960,"y":496,"w":272,"h":168,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"m_claude","type":"value","x":976,"y":512,"w":240,"h":136,"z":1,"props":{"source":"quota_claude_tuan","label":"CLAUDE TUẦN","decimals":0,"size":56,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}}],"ai_quota":[{"id":"c_bg","type":"rect","x":16,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"c_hdr","type":"text","x":40,"y":112,"w":352,"h":40,"z":1,"props":{"text":"CLAUDE","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"c_g5","type":"gauge","x":80,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_claude_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"c_b5","type":"bar","x":40,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"c_bt","type":"bar","x":40,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"c_vt","type":"value","x":40,"y":608,"w":352,"h":80,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"label_size":13,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"g_bg","type":"rect","x":440,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"g_hdr","type":"text","x":464,"y":112,"w":352,"h":40,"z":1,"props":{"text":"GEMINI","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"g_g5","type":"gauge","x":504,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_gemini_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"g_b5","type":"bar","x":464,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"g_bt","type":"bar","x":464,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"g_vt","type":"value","x":464,"y":608,"w":352,"h":80,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"label_size":13,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"o_bg","type":"rect","x":864,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"o_hdr","type":"text","x":888,"y":112,"w":352,"h":40,"z":1,"props":{"text":"OPENCODE","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"o_g5","type":"gauge","x":928,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_opencode_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"o_b5","type":"bar","x":888,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}},{"id":"o_bt","type":"bar","x":888,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}},{"id":"o_bm","type":"bar","x":888,"y":608,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_thang","label":"OpenCode tháng","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}}],"doc_tongquan2":[{"id":"q_bg","type":"rect","x":24,"y":984,"w":672,"h":272,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#253452"}},{"id":"d2_q_hdr","type":"text","x":48,"y":1000,"w":320,"h":28,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":18,"font":"ChakraPetch-Bold","color":"#94a3b8"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":1040,"w":304,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":368,"y":1040,"w":304,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":48,"y":1112,"w":304,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":368,"y":1112,"w":304,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":48,"y":1184,"w":304,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":368,"y":1184,"w":304,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"value_size":22,"label_color":"#8491a6"}}],"doc_toigian":[{"id":"dt_cl","type":"value","x":464,"y":1016,"w":176,"h":112,"z":1,"props":{"source":"quota_claude_tuan","label":"CLAUDE TUẦN","decimals":0,"size":44,"label_size":14,"color":"#3fb950","align":"right","warn":50,"hot":20,"invert_threshold":true}}]}'

_REV3_QUOTA_UPGRADES_CACHE: dict[str, dict[str, list[dict[str, Any]]]] | None = None


def _rev3_quota_upgrades() -> dict[str, dict[str, list[dict[str, Any]]]]:
    """Tra {tpl_id: {'old': [...], 'new': [...]}} da chuan hoa cho 16 template co quota."""
    global _REV3_QUOTA_UPGRADES_CACHE
    if _REV3_QUOTA_UPGRADES_CACHE is not None:
        return _REV3_QUOTA_UPGRADES_CACHE
    raw = json.loads(_REV3_QUOTA_GROUPS_JSON)
    out: dict[str, dict[str, list[dict[str, Any]]]] = {}
    for tid, raw_old in raw.items():
        old_norm = []
        for i, w in enumerate(raw_old):
            nw = _normalize_widget(w, f"q{i + 1}")
            if nw is not None:
                old_norm.append(nw)
        if not old_norm:
            continue
        xs = [w["x"] for w in old_norm]
        ys = [w["y"] for w in old_norm]
        x2s = [w["x"] + w["w"] for w in old_norm]
        y2s = [w["y"] + w["h"] for w in old_norm]
        rx, ry, rw, rh = min(xs), min(ys), max(x2s) - min(xs), max(y2s) - min(ys)
        if tid in _QUOTA_STYLES:
            raw_new = _quota_block(rx, ry, rw, rh, **_QUOTA_STYLES[tid])
        elif tid == "ai_quota":
            raw_new = _ai_quota_cards(rx, ry, rw, rh)
        elif tid == "toigian":
            raw_new = _quota_weekly_block(
                rx,
                ry,
                rw,
                rh,
                bg_id="c4_bg",
                rect_props={"fill": "#11151f", "alpha": 225, "radius": 16, "outline": "#222a3a", "border_width": 1},
                track="#1c222f",
            )
        elif tid == "doc_toigian":
            raw_new = _quota_weekly_block(rx, ry, rw, rh, bg_id=None, show_bar=False)
        else:
            continue
        new_norm = []
        for i, w in enumerate(raw_new):
            nw = _normalize_widget(w, f"qn{i + 1}")
            if nw is not None:
                new_norm.append(nw)
        out[tid] = {"old": old_norm, "new": new_norm}
    _REV3_QUOTA_UPGRADES_CACHE = out
    return out


def _upgrade_edited_quota_widgets(tpl_id: str, widgets: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Neu nhom quota cua layout da sua con y nhu rev 3 thi thay bang khoi 5 nguon trong dung khung cu."""
    spec = _rev3_quota_upgrades().get(tpl_id)
    if not spec:
        return widgets
    old_ws = spec["old"]
    old_by_id = {w["id"]: w for w in old_ws}
    found: list[tuple[int, dict[str, Any]]] = []
    for idx, w in enumerate(widgets):
        wid = w.get("id")
        if wid in old_by_id:
            found.append((idx, w))
        else:
            src = str((w.get("props") or {}).get("source") or "")
            if src.startswith("quota_"):
                return widgets
    if len(found) != len(old_ws):
        return widgets
    seen_ids = set()
    for _, w in found:
        wid = w["id"]
        if wid in seen_ids or w != old_by_id[wid]:
            return widgets
        seen_ids.add(wid)
    if len(seen_ids) != len(old_by_id):
        return widgets
    first_idx = found[0][0]
    replaced = copy.deepcopy(spec["new"])
    out: list[dict[str, Any]] = []
    inserted = False
    for idx, w in enumerate(widgets):
        if idx == first_idx:
            out.extend(replaced)
            inserted = True
        if w.get("id") in old_by_id:
            continue
        out.append(w)
    if not inserted:
        out.extend(replaced)
    return out


def fill_cfg(cfg: dict[str, Any]) -> dict[str, Any]:
    """Dam bao cfg['turzx'] du truong hop le; tra ve chinh dict do."""
    t = cfg.setdefault("turzx", {})
    if not isinstance(t, dict):
        t = {}
        cfg["turzx"] = t
    t["enabled"] = bool(t.get("enabled", True))
    try:
        t["brightness"] = max(0, min(100, int(t.get("brightness", 80))))
    except (TypeError, ValueError):
        t["brightness"] = 80
    try:
        rot = int(t.get("rotate", 0)) % 360
    except (TypeError, ValueError):
        rot = 0
    t["rotate"] = rot if rot in ROTATE_VALUES else 0
    try:
        fps = int(round(float(t.get("fps", 2))))
    except (TypeError, ValueError):
        fps = 2
    t["fps"] = max(1, min(FPS_MAX, fps))
    t["quota_state"] = str(t.get("quota_state") or "")
    layouts = t.get("layouts")
    if not isinstance(layouts, dict) or not layouts:
        layouts = default_layouts()
    else:
        tpls = _layout_templates()
        upgraded: dict[str, dict[str, Any]] = {}
        for k, v in layouts.items():
            lid = str(k)
            norm = normalize_layout(lid, v)
            saved_name = str(v["name"]) if isinstance(v, dict) and v.get("name") else ""
            tpl_id = str(norm.get("template") or "")
            if not norm.get("edited"):
                if tpl_id and tpl_id in tpls:
                    tpl_rev = int(tpls[tpl_id].get("rev", 1))
                    cur_rev = norm.get("rev")
                    if cur_rev is None or int(cur_rev) < tpl_rev:
                        norm = copy.deepcopy(tpls[tpl_id])
                        if saved_name:
                            norm["name"] = saved_name
                elif not tpl_id and "rev" not in norm and lid in LEGACY_TEMPLATE_IDS and lid in tpls:
                    norm = copy.deepcopy(tpls[lid])
                    if saved_name:
                        norm["name"] = saved_name
            else:
                eff_tpl_id = tpl_id or (lid if lid in tpls else "")
                if eff_tpl_id and eff_tpl_id in tpls:
                    tpl_rev = int(tpls[eff_tpl_id].get("rev", 1))
                    cur_rev = norm.get("rev")
                    if cur_rev is None or int(cur_rev) < tpl_rev:
                        norm["widgets"] = _upgrade_edited_quota_widgets(eff_tpl_id, norm.get("widgets") or [])
                        norm["rev"] = tpl_rev
                        norm["edited"] = True
            upgraded[lid] = norm
        layouts = upgraded
    t["layouts"] = layouts
    active = str(t.get("active") or "")
    if active not in layouts:
        active = next(iter(layouts))
    t["active"] = active
    return t


# ---------------------------------------------------------------- lich su ----
class History:
    """Vong dem gia tri cho graph: toi da 10 phut moi nguon (1 mau/giay)."""

    def __init__(self, seconds: float = HISTORY_SECONDS, rate: float = HISTORY_RATE):
        self.maxlen = max(1, int(round(float(seconds) * float(rate))))
        self._data: dict[str, deque] = {}
        self._lock = threading.Lock()

    def append(self, key: str, value: Any) -> None:
        v = _to_float(value)
        with self._lock:
            dq = self._data.get(key)
            if dq is None:
                dq = deque(maxlen=self.maxlen)
                self._data[key] = dq
            dq.append(v)

    def extend(self, data: dict[str, Any], keys: Any = None) -> None:
        if keys is None:
            keys = list(data.keys())
        for key in keys:
            self.append(key, data.get(key))

    def values(self, key: str) -> list[float | None]:
        with self._lock:
            return list(self._data.get(key, ()))

    def snapshot(self, keys: Any = None) -> dict[str, list[float | None]]:
        with self._lock:
            if keys is None:
                return {k: list(v) for k, v in self._data.items()}
            return {k: list(self._data.get(k, ())) for k in keys}

    def clear(self) -> None:
        with self._lock:
            self._data.clear()


# ---------------------------------------------------------------- nguon du lieu ----------
def _hub_parts(key: Any) -> tuple[str, str, str]:
    """(tien to, nguon, nhan) cua mot khoa SensorHub."""
    s = str(key)
    prefix = ""
    rest = s
    if s.startswith("[") and "]" in s:
        i = s.find("]")
        prefix = s[1:i]
        rest = s[i + 1:].strip()
    if " / " in rest:
        sensor, label = rest.rsplit(" / ", 1)
    else:
        sensor, label = "", rest
    return prefix, sensor.lower(), label.lower()


def _hub_num(raw: Any) -> float | None:
    if isinstance(raw, (tuple, list)):
        return _to_float(raw[0]) if raw else None
    return _to_float(raw)


def _hub_unit(raw: Any) -> str:
    if isinstance(raw, (tuple, list)) and len(raw) >= 2:
        return str(raw[1] or "")
    return ""


def _find_hub(
    hub: dict[str, Any],
    labels: tuple[str, ...] | list[str],
    *,
    sensor_pats: tuple[str, ...] | list[str] | None = None,
    prefixes: tuple[str, ...] | None = None,
    starts: bool = False,
) -> tuple[Any, str] | None:
    """Dong dau tien khop nhan (va nguon neu co). Tra (value, unit) tho."""
    for key, raw in hub.items():
        prefix, sensor, label = _hub_parts(key)
        if prefixes and prefix not in prefixes:
            continue
        if sensor_pats and not any(sp in sensor for sp in sensor_pats):
            continue
        matched = False
        for want in labels:
            w = want.lower()
            if starts:
                if label.startswith(w):
                    matched = True
                    break
            elif label == w or w in label:
                matched = True
                break
        if matched:
            return raw, _hub_unit(raw)
    return None


def _pair_hub(raw: Any) -> tuple[float | None, str]:
    return _hub_num(raw), _hub_unit(raw)


class DataFeed:
    """Doc moi nguon du lieu cua man TURZX tu Astryx + psutil + quota."""

    def __init__(self, ctrl):
        self.ctrl = ctrl
        self._lock = threading.Lock()
        self._prev_net = None
        self._prev_disk = None

    def build(self, now: float | None = None) -> tuple[OrderedDict[str, Any], OrderedDict[str, dict[str, Any]]]:
        now_mono = time.monotonic() if now is None else float(now)
        ctrl = self.ctrl
        data: OrderedDict[str, Any] = OrderedDict((k, None) for k in _SOURCE_BASE)
        reg: OrderedDict[str, dict[str, Any]] = OrderedDict(
            (k, {"key": k, "label": v[0], "unit": v[1], "group": v[2]}) for k, v in _SOURCE_BASE.items()
        )

        def ensure_reg(key: str, label: str, unit: str, group: str) -> None:
            if key in reg:
                reg[key]["label"] = label
                if unit:
                    reg[key]["unit"] = unit
                reg[key]["group"] = group
            else:
                reg[key] = {"key": key, "label": label, "unit": unit, "group": group}

        # -- hub cam bien Astryx (LHM + HWiNFO shared memory + FPS + [Tong hop]) --
        hub: dict[str, Any] = {}
        try:
            hub_obj = ctrl._get_hub()
            raw = hub_obj.read() if hub_obj is not None else {}
            if isinstance(raw, dict):
                hub = raw
        except Exception:
            hub = {}

        # CPU
        cpu_temp = _hub_num(hub.get(_HUB_CPU))
        if cpu_temp is None:
            found = _find_hub(
                hub,
                (
                    "cpu (tctl/tdie)",
                    "cpu (tctl)",
                    "cpu temperature",
                    "core (tctl/tdie)",
                    "core (tctl)",
                    "ccds max (tdie)",
                    "package",
                ),
                sensor_pats=("cpu", "nuvoton"),
            )
            if found:
                cpu_temp = _hub_num(found[0])
        if cpu_temp is None:
            cpu_temp = _to_float(getattr(ctrl, "_cpu_temp", None))
        data["cpu_temp"] = cpu_temp

        load = _find_hub(
            hub,
            ("load", "total cpu usage", "tổng mức sử dụng cpu", "cpu total"),
            sensor_pats=("cpu",),
            prefixes=("Tự đọc", "Cơ bản", "HWiNFO"),
        )
        data["cpu_load"] = _hub_num(load[0]) if load else None

        power = _find_hub(
            hub,
            ("package power", "cpu package power", "mức tiêu thụ toàn bộ nguồn của cpu", "cpu power"),
            sensor_pats=("cpu",),
        )
        data["cpu_power"] = _hub_num(power[0]) if power else None

        clock = None
        for cand in ("[Tự đọc] CPU / Clock", "[Cơ bản] CPU / Clock", "[HWiNFO] CPU / Clock"):
            if cand in hub:
                clock = _hub_num(hub[cand])
                if clock is not None:
                    break
        if clock is None:
            found = _find_hub(hub, ("core clocks (avg)",), prefixes=("HWiNFO",))
            if found:
                clock = _hub_num(found[0])
        if clock is None:
            clock = _to_float(getattr(ctrl, "_cpu_clock", None))
        data["cpu_clock"] = clock

        clock_max = None
        for cand in ("[Tự đọc] CPU / Clock Max", "[Cơ bản] CPU / Clock Max"):
            if cand in hub:
                clock_max = _hub_num(hub[cand])
                if clock_max is not None:
                    break
        if clock_max is None:
            found = _find_hub(hub, ("core clocks max",), prefixes=("HWiNFO",))
            if found:
                clock_max = _hub_num(found[0])
        data["cpu_clock_max"] = clock_max

        # GPU (NVML sampler cua Astryx giu nguyen, khong doc/ghi I2C AORUS)
        smp = getattr(ctrl, "_gpu_sample", None) or {}
        if not isinstance(smp, dict):
            smp = {}
        data["gpu_temp"] = _to_float(smp.get("temp"))
        data["gpu_load"] = _to_float(smp.get("use"))
        data["gpu_power"] = _to_float(smp.get("pw"))
        data["gpu_clock"] = _to_float(smp.get("clk"))
        data["gpu_mem_clock"] = _to_float(smp.get("mclk"))
        data["gpu_vram"] = _to_float(smp.get("mu"))
        data["gpu_fan"] = _to_float(smp.get("fan"))
        if data["gpu_temp"] is None:
            found = _find_hub(hub, ("gpu temperature", "nhiệt độ gpu"), sensor_pats=("dgpu", "gpu"))
            if found:
                data["gpu_temp"] = _hub_num(found[0])
        if data["gpu_load"] is None:
            found = _find_hub(hub, ("gpu core load", "tải trọng lõi gpu"), sensor_pats=("dgpu", "gpu"))
            if found:
                data["gpu_load"] = _hub_num(found[0])
        if data["gpu_power"] is None:
            found = _find_hub(
                hub,
                ("gpu power", "mức tiêu thụ điện năng của dòng gpu", "gpu sự tiêu thụ năng lượng"),
                sensor_pats=("dgpu", "gpu"),
            )
            if found:
                data["gpu_power"] = _hub_num(found[0])
        if data["gpu_vram"] is None:
            found = _find_hub(hub, ("gpu memory usage", "sử dụng bộ nhớ gpu"), sensor_pats=("dgpu", "gpu"))
            if found:
                data["gpu_vram"] = _hub_num(found[0])

        # RAM
        ram_temps: list[float] = []
        for key, raw in hub.items():
            prefix, sensor, label = _hub_parts(key)
            unit = _hub_unit(raw)
            if prefix in ("Tự đọc", "Cơ bản") and sensor == "ram" and "c" in unit.lower():
                if label in ("load", "used", "available") or "clock" in label:
                    continue
                v = _hub_num(raw)
                if v is not None:
                    ram_temps.append(v)
            elif prefix == "HWiNFO" and ("dimm" in sensor) and ("spd hub" in label) and "c" in unit.lower():
                v = _hub_num(raw)
                if v is not None:
                    ram_temps.append(v)
        ram_temps = ram_temps[:2] if len(ram_temps) <= 2 else ram_temps
        if ram_temps:
            data["ram_temp_1"] = ram_temps[0]
            data["ram_temp_2"] = ram_temps[1] if len(ram_temps) > 1 else None
            data["ram_temp"] = max(ram_temps)
        else:
            data["ram_temp"] = None

        ram_load = None
        for cand in ("[Tự đọc] RAM / Load", "[Cơ bản] RAM / Load"):
            if cand in hub:
                ram_load = _hub_num(hub[cand])
                if ram_load is not None:
                    break
        if ram_load is None:
            found = _find_hub(hub, ("physical memory load", "tải bộ nhớ vật lý"), prefixes=("HWiNFO",))
            if found:
                ram_load = _hub_num(found[0])
        ram_used_gb = None
        for cand in ("[Tự đọc] RAM / Used", "[Cơ bản] RAM / Used"):
            if cand in hub:
                v = _hub_num(hub[cand])
                if v is not None:
                    ram_used_gb = v
                    break
        if ram_used_gb is None:
            found = _find_hub(hub, ("physical memory used", "bộ nhớ vật lý được sử dụng"), prefixes=("HWiNFO",))
            if found:
                v = _hub_num(found[0])
                unit = found[1].upper()
                if v is not None:
                    ram_used_gb = v / 1024.0 if "MB" in unit else v
        ram_total_gb = None
        try:
            import psutil  # noqa: PLC0415

            vm = psutil.virtual_memory()
            ram_total_gb = vm.total / (1024 ** 3)
            if ram_used_gb is None:
                ram_used_gb = (vm.total - vm.available) / (1024 ** 3)
            if ram_load is None:
                ram_load = float(vm.percent)
        except Exception:
            pass
        data["ram_load"] = ram_load
        data["ram_used_gb"] = ram_used_gb
        data["ram_total_gb"] = ram_total_gb
        if data["ram_temp"] is None:
            data["ram_temp"] = _hub_num(hub.get(_HUB_RAM))

        # Quat / bom: _fan_snap + ten theo label trong cfg mb_fan
        fc = {}
        try:
            import fan_mb  # noqa: PLC0415

            applied = getattr(ctrl, "applied", None) or {}
            fc = fan_mb.fill_cfg(applied)
        except Exception:
            fc = {}
        channels = (fc.get("channels") or {}) if isinstance(fc, dict) else {}
        snap = getattr(ctrl, "_fan_snap", None) or []
        pump_set = False
        for item in snap:
            if not isinstance(item, dict):
                continue
            try:
                idx = int(item.get("idx", item.get("id", 0)))
            except (TypeError, ValueError):
                continue
            c = channels.get(str(idx), {}) if isinstance(channels.get(str(idx)), dict) else {}
            label = str(c.get("label") or "").strip() or str(item.get("hw_name") or "").strip() or f"Fan #{idx + 1}"
            rpm = _to_float(item.get("rpm"))
            pwm = _to_float(item.get("pwm"))
            key = f"fan_{idx}"
            ensure_reg(key, label, "RPM", "Quạt")
            data[key] = rpm
            kpwm = f"{key}_pwm"
            ensure_reg(kpwm, f"PWM {label}", "%", "Quạt")
            data[kpwm] = pwm
            is_pump = bool(c.get("pump")) or str(c.get("spot") or "").startswith("w_pump")
            txt = (label + " " + str(item.get("hw_name") or "")).lower()
            if any(w in txt for w in ("pump", "bơm", "bom", "ddc")):
                is_pump = True
            if is_pump and not pump_set:
                pump_set = True
                data["pump_rpm"] = rpm
                data["pump_pwm"] = pwm
                ensure_reg("pump_rpm", label, "RPM", "Nước")
                ensure_reg("pump_pwm", f"PWM {label}", "%", "Nước")
        if data["pump_rpm"] is None:
            found = _find_hub(hub, ("w_pump+", "w_pump", "water pump"), sensor_pats=("nuvoton",))
            if found:
                data["pump_rpm"] = _hub_num(found[0])

        # Nuoc lam mat tu khoa ao [Tong hop] (uu tien truoc HWiNFO)
        vw_raw = hub.get(_HUB_WATER)
        vw = _hub_num(vw_raw)
        if vw is not None:
            data["water_temp"] = vw
            vw_unit = _hub_unit(vw_raw)
            if vw_unit:
                reg["water_temp"]["unit"] = vw_unit

        # D5 NEXT tu khoa [D5 NEXT] (chi lay nhan chinh xac)
        _d5_labels = {
            "nhiệt độ nước": ("d5_temp", "Nhiệt độ nước D5 NEXT", "°C"),
            "tốc độ bơm": ("d5_pump", "Tốc độ bơm D5 NEXT", "RPM"),
            "mức bơm": ("d5_pump_pct", "Mức bơm D5 NEXT", "%"),
            "công suất bơm": ("d5_watt", "Công suất bơm D5 NEXT", "W"),
        }
        d5_flow = None
        for key, raw in hub.items():
            prefix, _sensor, label = _hub_parts(key)
            if str(prefix).upper() != "D5 NEXT":
                continue
            if label == "lưu lượng":
                fv = _hub_num(raw)
                if fv is not None:
                    d5_flow = fv
                continue
            spec = _d5_labels.get(label)
            if spec is None:
                continue
            dk, dlabel, dunit = spec
            v = _hub_num(raw)
            if v is None:
                continue
            unit = _hub_unit(raw) or dunit
            ensure_reg(dk, dlabel, unit, "Nước")
            data[dk] = v
            if unit:
                reg[dk]["unit"] = unit
        if data["water_flow"] is None and d5_flow is not None:
            data["water_flow"] = d5_flow
        if data["pump_rpm"] is None and data["d5_pump"] is not None:
            data["pump_rpm"] = data["d5_pump"]

        # LEAKSHIELD tu khoa [LEAKSHIELD] (chi lay nhan chinh xac)
        _leak_labels = {
            "áp suất": "leak_pressure",
            "nhiệt độ 1": "leak_temp1",
            "nhiệt độ 2": "leak_temp2",
            "lưu lượng": "leak_flow",
            "tốc độ bơm": "leak_pump",
        }
        for key, raw in hub.items():
            prefix, _sensor, label = _hub_parts(key)
            if str(prefix).upper() != "LEAKSHIELD":
                continue
            lk = _leak_labels.get(label)
            if lk is None:
                continue
            v = _hub_num(raw)
            if v is None:
                continue
            data[lk] = v
            unit = _hub_unit(raw)
            if unit:
                reg[lk]["unit"] = unit
        if data["water_flow"] is None and data["leak_flow"] is not None:
            data["water_flow"] = data["leak_flow"]
        if data["pump_rpm"] is None and data["leak_pump"] is not None:
            data["pump_rpm"] = data["leak_pump"]

        # Nuoc / LEAKSHIELD trong HWiNFO (fallback)
        leak_idx = 0
        for key, raw in hub.items():
            prefix, sensor, label = _hub_parts(key)
            if prefix not in ("HWiNFO", "Tự đọc", "Cơ bản"):
                continue
            unit = _hub_unit(raw)
            v = _hub_num(raw)
            if data["water_temp"] is None and (
                "t_sensor" in label or "water temperature" in label or "nhiệt độ nước" in label
            ):
                data["water_temp"] = v
                if unit:
                    reg["water_temp"]["unit"] = unit
            if data["water_flow"] is None and ("flow" in label or "lưu lượng" in label) and (
                "water" in label or "nước" in label or "leak" in sensor or "leak" in label
            ):
                data["water_flow"] = v
                if unit:
                    reg["water_flow"]["unit"] = unit
            if "leakshield" in sensor or "leakshield" in label:
                if "flow" in label or "lưu lượng" in label:
                    if data["water_flow"] is None:
                        data["water_flow"] = v
                        if unit:
                            reg["water_flow"]["unit"] = unit
                elif "temp" in label or "nhiệt" in label:
                    if data["water_temp"] is None:
                        data["water_temp"] = v
                        if unit:
                            reg["water_temp"]["unit"] = unit
                else:
                    leak_idx += 1
                    lk = f"hwinfo_leak_{leak_idx}"
                    nice = (sensor or "LEAKSHIELD").replace("hwinfo", "").strip()
                    ensure_reg(lk, f"{nice} / {label}".strip(" /")[:60], unit, "Nước")
                    data[lk] = (v, unit) if unit else v

        if data["cpu_temp"] is not None and data["water_temp"] is not None:
            data["water_delta"] = round(float(data["cpu_temp"]) - float(data["water_temp"]), 1)

        # O dia: nhiet SSD tu reader san co, fallback hub; I/O psutil
        drives: list[dict[str, Any]] = []
        try:
            r = ctrl._ssd_reader() if hasattr(ctrl, "_ssd_reader") else None
            if r is not None:
                snap_drives = r.storage_snapshot(with_hist=False).get("drives") or []
                drives = [d for d in snap_drives if isinstance(d, dict)]
        except Exception:
            drives = []
        if not drives:
            for key, raw in hub.items():
                prefix, sensor, label = _hub_parts(key)
                unit = _hub_unit(raw)
                if prefix in ("Tự đọc", "Cơ bản") and sensor == "ssd" and "c" in unit.lower():
                    drives.append({"name": label, "temp": _hub_num(raw)})
                elif prefix == "HWiNFO" and sensor.startswith("s.m.a.r.t") and (
                    "drive temperature" in label or "nhiệt độ đĩa" in label
                ):
                    name = sensor[len("s.m.a.r.t.:"):].strip() if sensor.startswith("s.m.a.r.t.:") else sensor
                    drives.append({"name": name or "SSD", "temp": _hub_num(raw)})
        temp_vals = []
        for i, d in enumerate(drives[:8]):
            key = f"disk_{i}_temp"
            name = str(d.get("name") or f"SSD {i + 1}")
            ensure_reg(key, name[:28], "°C", "Ổ đĩa")
            t = _to_float(d.get("temp"))
            data[key] = t
            if t is not None:
                temp_vals.append(t)
        data["disk_temp"] = max(temp_vals) if temp_vals else None

        # Toc do mang (rx/tx) va o dia (read/write) tinh tu counter psutil
        try:
            import psutil  # noqa: PLC0415

            net = psutil.net_io_counters()
            if net is not None:
                with self._lock:
                    prev = self._prev_net
                    dt = now_mono - prev[0] if prev is not None else 0
                    if prev is not None and dt > 0:
                        data["net_rx"] = max(0, net.bytes_recv - prev[1].bytes_recv) / dt / 1e6
                        data["net_tx"] = max(0, net.bytes_sent - prev[1].bytes_sent) / dt / 1e6
            disks_io = psutil.disk_io_counters()
            if disks_io is not None:
                with self._lock:
                    prev = self._prev_disk
                    dt = now_mono - prev[0] if prev is not None else 0
                    if prev is not None and dt > 0:
                        data["disk_read"] = max(0, disks_io.read_bytes - prev[1].read_bytes) / dt / 1e6
                        data["disk_write"] = max(0, disks_io.write_bytes - prev[1].write_bytes) / dt / 1e6
            with self._lock:
                self._prev_net = (now_mono, net)
                self._prev_disk = (now_mono, disks_io)
        except Exception:
            pass

        # FPS PresentMon qua Hub ([Tong hop] FPS)
        fps = _hub_num(hub.get(_HUB_FPS))
        if fps is None:
            found = _find_hub(hub, ("fps",), prefixes=("Tổng hợp",))
            if found:
                fps = _hub_num(found[0])
        data["fps"] = fps

        # Quota AI (Claude / Gemini / OpenCode, theo %)
        try:
            tcfg = (getattr(ctrl, "cfg", None) or {}).get("turzx") or {}
            override = str(tcfg.get("quota_state") or "").strip() or None
            block = quota.load(override)
        except Exception:
            block = None
        if isinstance(block, dict):
            data["quota_stale"] = bool(block.get("stale"))  # co noi bo, khong dang ky lam nguon
            for pool in block.get("pools") or []:
                if not isinstance(pool, dict):
                    continue
                pid = str(pool.get("id") or "").strip()
                if not pid:
                    continue
                pname = str(pool.get("name") or pid)
                buckets = [b for b in (pool.get("buckets") or []) if isinstance(b, dict)]
                if not buckets:
                    continue
                primary_key = f"quota_{pid}"
                base_label = _SOURCE_BASE[primary_key][0] if primary_key in _SOURCE_BASE else pname
                ensure_reg(primary_key, base_label, "%", "AI")
                data[primary_key] = _to_float(buckets[0].get("left"))
                for b in buckets:
                    blabel = str(b.get("label") or "").strip()
                    slug = _slug(blabel)
                    k2 = f"quota_{pid}_{slug}"
                    k2_label = _SOURCE_BASE[k2][0] if k2 in _SOURCE_BASE else f"{pname} {blabel}".strip()
                    ensure_reg(k2, k2_label, "%", "AI")
                    data[k2] = _to_float(b.get("left"))

        return data, reg

    def data(self, now: float | None = None) -> OrderedDict[str, Any]:
        return self.build(now)[0]

    def sources(self, now: float | None = None) -> list[dict[str, Any]]:
        data, reg = self.build(now)
        out = []
        for key, meta in reg.items():
            raw = data.get(key)
            out.append(
                {
                    "key": key,
                    "label": meta.get("label", key),
                    "unit": meta.get("unit", ""),
                    "group": meta.get("group", ""),
                    "value": _to_float(raw),
                }
            )
        return out


# ---------------------------------------------------------------- doc/cache anh ----
_IMAGE_CACHE: OrderedDict[str, dict[str, Any]] = OrderedDict()
_IMAGE_CACHE_LOCK = threading.Lock()
_IMAGE_CACHE_MAX = 12


def resolve_path(value: Any) -> str | None:
    if not value:
        return None
    s = os.path.expandvars(os.path.expanduser(os.fspath(value)))
    if os.path.isabs(s):
        return s if os.path.isfile(s) else None
    candidates = [
        os.path.abspath(s),
        os.path.join(TURZX_ASSET_DIR, s),
        os.path.join(ASTRYX_ASSET_DIR, s),
        os.path.join(BASE_DIR, s),
        os.path.join(TURZX_DIR, s),
    ]
    for c in candidates:
        if os.path.isfile(c):
            return c
    return None


def _load_media(path: str) -> dict[str, Any] | None:
    """Nap anh/GIF vao cache: {'frames': [RGBA...], 'durations': [ms...]}."""
    try:
        st = os.stat(path)
    except OSError:
        return None
    with _IMAGE_CACHE_LOCK:
        cached = _IMAGE_CACHE.get(path)
        if cached and cached.get("mtime") == st.st_mtime and cached.get("size") == st.st_size:
            _IMAGE_CACHE.move_to_end(path)
            return cached
    frames: list[Image.Image] = []
    durations: list[int] = []
    try:
        with Image.open(path) as im:
            n = int(getattr(im, "n_frames", 1) or 1)
            n = min(n, 120)
            for i in range(n):
                try:
                    im.seek(i)
                except Exception:
                    if i > 0:
                        break
                try:
                    durations.append(max(20, int(im.info.get("duration") or 100)))
                except Exception:
                    durations.append(100)
                frames.append(im.convert("RGBA"))
    except Exception:
        return None
    if not frames:
        return None
    entry = {"mtime": st.st_mtime, "size": st.st_size, "frames": frames, "durations": durations}
    with _IMAGE_CACHE_LOCK:
        _IMAGE_CACHE[path] = entry
        while len(_IMAGE_CACHE) > _IMAGE_CACHE_MAX:
            _IMAGE_CACHE.popitem(last=False)
    return entry


def gif_frame_index(media: dict[str, Any], t: float) -> int:
    frames = media.get("frames") or []
    if len(frames) <= 1:
        return 0
    durations = media.get("durations") or [100] * len(frames)
    total = sum(durations) or 100
    pos = int(max(0.0, t) * 1000.0) % total
    acc = 0
    for i, d in enumerate(durations):
        acc += d
        if pos < acc:
            return i
    return len(frames) - 1


def _fit_rgba(im: Image.Image, size: tuple[int, int], fit: str = "cover") -> Image.Image:
    im = im.convert("RGBA")
    w, h = max(1, int(size[0])), max(1, int(size[1]))
    fit = str(fit or "cover").lower()
    if fit == "stretch":
        return im.resize((w, h), Image.Resampling.LANCZOS)
    if fit == "contain":
        out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        tmp = ImageOps.contain(im, (w, h), Image.Resampling.LANCZOS)
        out.alpha_composite(tmp, ((w - tmp.width) // 2, (h - tmp.height) // 2))
        return out
    return ImageOps.fit(im, (w, h), Image.Resampling.LANCZOS)


# ---------------------------------------------------------------- ve text ----
def _text_bbox(font, text: str) -> tuple[int, int, int, int]:
    try:
        return font.getbbox(text)
    except Exception:
        return (0, 0, len(str(text)) * 8, 12)


def _line_height(font) -> int:
    b = _text_bbox(font, "Ágỹ")
    return max(1, int(b[3] - b[1]))


def _measure_line(font, line: str, letter_spacing: float = 0.0) -> float:
    if not letter_spacing:
        return float(font.getlength(line))
    s = unicodedata.normalize("NFC", str(line))
    if not s:
        return 0.0
    return sum(float(font.getlength(ch)) for ch in s) + float(letter_spacing) * max(0, len(s) - 1)


def _fit_font(name: str, size: int, text: str, max_w: float, max_h: float, min_size: int = 6, letter_spacing: float = 0.0):
    """Thu nho co chu cho vua khung; tra (font, size, lines, line_h)."""
    size = max(min_size, int(size))
    lines = str(text).split("\n")
    while size >= min_size:
        font = get_font(name, size)
        w = max((_measure_line(font, line, letter_spacing) for line in lines), default=0.0)
        lh = _line_height(font)
        total_h = lh * len(lines) + max(0, len(lines) - 1) * max(1, int(size * 0.18))
        if (max_w <= 0 or w <= max_w) and (max_h <= 0 or total_h <= max_h):
            return font, size, lines, lh
        if size <= min_size:
            return font, size, lines, lh
        size = max(min_size, int(size * 0.92) if int(size * 0.92) < size else size - 1)
    font = get_font(name, min_size)
    return font, min_size, lines, _line_height(font)


def _draw_text_block(
    draw: ImageDraw.ImageDraw,
    box: tuple[int, int, int, int],
    text: str,
    *,
    font_name: str,
    size: int,
    color: tuple[int, int, int, int],
    align: str = "left",
    valign: str = "middle",
    fit: bool = True,
    min_size: int = 6,
    letter_spacing: float = 0.0,
) -> None:
    x, y, w, h = box
    if not text or w <= 0 or h <= 0:
        return
    try:
        ls = float(letter_spacing or 0.0)
    except (TypeError, ValueError):
        ls = 0.0
    if fit:
        font, fsize, lines, lh = _fit_font(font_name, size, text, w, h, min_size=min_size, letter_spacing=ls)
    else:
        fsize = max(min_size, int(size))
        font = get_font(font_name, fsize)
        lines = str(text).split("\n")
        lh = _line_height(font)
    gap = max(1, int(fsize * 0.18))
    total_h = lh * len(lines) + gap * (len(lines) - 1)
    if valign == "top":
        cy = y
    elif valign == "bottom":
        cy = y + h - total_h - max(2, int(fsize * 0.16))
    else:
        cy = y + (h - total_h) / 2.0
    if not ls:
        if align == "center":
            ax, anchor_h = x + w / 2.0, "m"
        elif align == "right":
            ax, anchor_h = x + w, "r"
        else:
            ax, anchor_h = x, "l"
        for line in lines:
            # Pillow anchor "lt"/"mt"/"rt": dinh dong tren cung cua dong.
            draw.text((ax, cy), line, font=font, fill=color, anchor=anchor_h + "t")
            cy += lh + gap
        return
    # Co gian chu (letter_spacing): ve tung ky tu NFC
    for line in lines:
        s = unicodedata.normalize("NFC", line)
        lw = _measure_line(font, s, ls)
        if align == "center":
            cx = x + (w - lw) / 2.0
        elif align == "right":
            cx = x + w - lw
        else:
            cx = float(x)
        # Canh theo duong chan chu chung: anchor "lt" tung ky tu rieng le lam chu co dau cao
        # (vd "Ầ") tut xuong so voi chu khong dau.
        base = cy + font.getmetrics()[0]
        for ch in s:
            draw.text((cx, base), ch, font=font, fill=color, anchor="ls")
            cx += float(font.getlength(ch)) + ls
        cy += lh + gap


def _draw_text_styled(
    layer: Image.Image,
    box: tuple[int, int, int, int],
    text: str,
    *,
    font_name: str,
    size: int,
    color: tuple[int, int, int, int],
    align: str = "left",
    valign: str = "middle",
    fit: bool = True,
    min_size: int = 6,
    letter_spacing: float = 0.0,
    glow: float = 0.0,
    glow_color: tuple[int, int, int, int] | None = None,
    prism: bool = False,
) -> None:
    """Ve chu co tuy chon phat sang (glow), gian chu, hoac gradient lang kinh Astral."""
    if not text:
        return
    try:
        gl = max(0.0, float(glow or 0.0))
    except (TypeError, ValueError):
        gl = 0.0
    if gl <= 0.0 and not prism:
        draw = ImageDraw.Draw(layer, "RGBA")
        _draw_text_block(
            draw,
            box,
            text,
            font_name=font_name,
            size=size,
            color=color,
            align=align,
            valign=valign,
            fit=fit,
            min_size=min_size,
            letter_spacing=letter_spacing,
        )
        return
    W, H = layer.size
    if prism:
        # Tao mat na chu -> to gradient lang kinh
        mask = Image.new("L", (W, H), 0)
        md = ImageDraw.Draw(mask)
        _draw_text_block(
            md,
            box,
            text,
            font_name=font_name,
            size=size,
            color=255,  # type: ignore[arg-type]
            align=align,
            valign=valign,
            fit=fit,
            min_size=min_size,
            letter_spacing=letter_spacing,
        )
        fg = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        bx, by, bw, bh = box
        pgrad = _make_prism_image(max(1, bw), max(1, bh), "horizontal", 255)
        fg.paste(pgrad, (max(0, bx), max(0, by)))
        fg.putalpha(mask)
        if gl > 0.0:
            glayer = fg.filter(ImageFilter.GaussianBlur(radius=max(1.0, gl * 0.8)))
            layer.alpha_composite(glayer)
        layer.alpha_composite(fg)
        return
    # Glow don sac + chu sac net ben tren
    gc = glow_color if glow_color is not None else color
    glayer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glayer, "RGBA")
    _draw_text_block(
        gd,
        box,
        text,
        font_name=font_name,
        size=size,
        color=(gc[0], gc[1], gc[2], min(220, gc[3])),
        align=align,
        valign=valign,
        fit=fit,
        min_size=min_size,
        letter_spacing=letter_spacing,
    )
    glayer = glayer.filter(ImageFilter.GaussianBlur(radius=max(1.0, gl * 0.8)))
    layer.alpha_composite(glayer)
    draw = ImageDraw.Draw(layer, "RGBA")
    _draw_text_block(
        draw,
        box,
        text,
        font_name=font_name,
        size=size,
        color=color,
        align=align,
        valign=valign,
        fit=fit,
        min_size=min_size,
        letter_spacing=letter_spacing,
    )


def _format_number(value: Any, decimals: Any, unit: str) -> str:
    v = _to_float(value)
    if v is None:
        return "--"
    try:
        d = int(decimals)
    except (TypeError, ValueError):
        d = 1
    d = max(0, min(4, d))
    num = f"{v:.{d}f}"
    u = str(unit or "")
    if not u:
        return num
    if u in ("°C", "%"):
        return f"{num}{u}"
    return f"{num} {u}"


def _threshold_triggered(value: Any, props: dict[str, Any]) -> bool:
    v = _to_float(value)
    if v is None:
        return False
    try:
        hot = float(props.get("hot") or 0)
    except (TypeError, ValueError):
        hot = 0.0
    try:
        warn = float(props.get("warn") or 0)
    except (TypeError, ValueError):
        warn = 0.0
    if bool(props.get("invert_threshold")):
        return (hot > 0 and v < hot) or (warn > 0 and v <= warn)
    return (hot > 0 and v >= hot) or (warn > 0 and v >= warn)


def _threshold_color(value: Any, props: dict[str, Any], default: Any) -> tuple[int, int, int, int]:
    v = _to_float(value)
    base = _color_rgba(props.get("color"), str(default or "#f4f7fc"))
    if v is not None:
        try:
            hot = float(props.get("hot") or 0)
        except (TypeError, ValueError):
            hot = 0
        try:
            warn = float(props.get("warn") or 0)
        except (TypeError, ValueError):
            warn = 0
        if bool(props.get("invert_threshold")):
            if hot > 0 and v < hot:
                return _color_rgba(props.get("hot_color"), "#ff2a5c")
            if warn > 0 and v <= warn:
                return _color_rgba(props.get("warn_color"), "#ffb826")
        else:
            if hot > 0 and v >= hot:
                return _color_rgba(props.get("hot_color"), "#ff2a5c")
            if warn > 0 and v >= warn:
                return _color_rgba(props.get("warn_color"), "#ffb826")
    return base


def _widget_label(props: dict[str, Any], source: str, labels: dict[str, str] | None = None) -> str:
    label = props.get("label")
    if label is not None and str(label).strip():
        return str(label)
    if labels and source and str(labels.get(source) or "").strip():
        return str(labels[source]).strip()
    return source_meta(source)[0] if source else ""


def _widget_unit(props: dict[str, Any], raw: Any, source: str) -> str:
    unit = props.get("unit")
    if unit is not None and str(unit).strip():
        return str(unit)
    u = _unit_from(raw)
    if u:
        return u
    return source_meta(source)[1] if source else ""


# ---------------------------------------------------------------- ve widget ----
def _draw_value(
    layer: Image.Image,
    wd: dict[str, Any],
    data: dict[str, Any],
    labels: dict[str, str] | None = None,
    pad: int = 0,
) -> None:
    W_full, H_full = layer.size
    w = max(1, W_full - 2 * pad)
    h = max(1, H_full - 2 * pad)
    props = wd.get("props") or {}
    src = str(props.get("source") or "")
    raw = data.get(src)
    val = _to_float(raw)
    unit = _widget_unit(props, raw, src)
    label = _widget_label(props, src, labels)
    show_label = bool(props.get("show_label", True)) and bool(label)
    align = str(props.get("align") or "left")
    label_size = int(props.get("label_size") or 16)
    value_size = int(props.get("size") or 48)
    label_color = _color_rgba(props.get("label_color"), "#8491a6")
    triggered = _threshold_triggered(val, props)
    use_prism = _is_prism(props, "color") and not triggered
    value_color = _threshold_color(val, props, props.get("color") or "#f4f7fc")
    try:
        glow = max(0.0, float(props.get("glow") or 0.0))
    except (TypeError, ValueError):
        glow = 0.0
    label_h = 0
    if show_label:
        label_h = max(int(label_size * 1.45), min(int(h * 0.36), label_size + 10))
        draw = ImageDraw.Draw(layer, "RGBA")
        _draw_text_block(
            draw,
            (pad, pad, w, label_h),
            label,
            font_name=str(props.get("label_font") or DEFAULT_FONT),
            size=label_size,
            color=label_color,
            align=align,
            valign="top",
        )
    vbox = (pad, pad + label_h, w, max(1, h - label_h))
    text = _format_number(val, props.get("decimals", 1), unit)
    _draw_text_styled(
        layer,
        vbox,
        text,
        font_name=str(props.get("font") or DEFAULT_NUM_FONT),
        size=value_size,
        color=value_color,
        align=align,
        valign="middle",
        glow=glow,
        prism=use_prism,
    )


def _sector_poly(cx: float, cy: float, r_out: float, r_in: float, a0: float, a1: float, steps: int = 4) -> list[tuple[float, float]]:
    pts: list[tuple[float, float]] = []
    for k in range(steps + 1):
        a = math.radians(a0 + (a1 - a0) * (k / steps))
        pts.append((cx + r_out * math.cos(a), cy + r_out * math.sin(a)))
    for k in range(steps, -1, -1):
        a = math.radians(a0 + (a1 - a0) * (k / steps))
        pts.append((cx + r_in * math.cos(a), cy + r_in * math.sin(a)))
    return pts


_GAUGE_CACHE: OrderedDict[tuple, Image.Image] = OrderedDict()
_GAUGE_CACHE_LOCK = threading.Lock()
_GAUGE_CACHE_MAX = 24
_GAUGE_CACHE_MAX_BYTES = 8 * 1024 * 1024
_GAUGE_CACHE_BYTES = 0


def clear_gauge_cache() -> None:
    """Xoa cache vong/cung ve sieu mau (huu ich cho test)."""
    global _GAUGE_CACHE_BYTES
    with _GAUGE_CACHE_LOCK:
        _GAUGE_CACHE.clear()
        _GAUGE_CACHE_BYTES = 0


def _gauge_cache_get(key: tuple) -> Image.Image | None:
    with _GAUGE_CACHE_LOCK:
        hit = _GAUGE_CACHE.get(key)
        if hit is not None:
            _GAUGE_CACHE.move_to_end(key)
        return hit


def _gauge_cache_put(key: tuple, img: Image.Image) -> None:
    global _GAUGE_CACHE_BYTES
    nb = int(img.width) * int(img.height) * 4
    if nb > _GAUGE_CACHE_MAX_BYTES:
        return
    with _GAUGE_CACHE_LOCK:
        old = _GAUGE_CACHE.pop(key, None)
        if old is not None:
            _GAUGE_CACHE_BYTES -= int(old.width) * int(old.height) * 4
        _GAUGE_CACHE[key] = img
        _GAUGE_CACHE_BYTES += nb
        while _GAUGE_CACHE and (len(_GAUGE_CACHE) > _GAUGE_CACHE_MAX or _GAUGE_CACHE_BYTES > _GAUGE_CACHE_MAX_BYTES):
            _, old = _GAUGE_CACHE.popitem(last=False)
            _GAUGE_CACHE_BYTES -= int(old.width) * int(old.height) * 4
        if _GAUGE_CACHE_BYTES < 0:
            _GAUGE_CACHE_BYTES = 0


def _draw_gauge(wd: dict[str, Any], data: dict[str, Any], labels: dict[str, str] | None = None) -> Image.Image:
    W = max(1, int(wd.get("w") or 240))
    H = max(1, int(wd.get("h") or 240))
    props = wd.get("props") or {}
    src = str(props.get("source") or "")
    raw = data.get(src)
    val = _to_float(raw)
    unit = _widget_unit(props, raw, src)
    label = _widget_label(props, src, labels)
    try:
        gmin = float(props.get("min", 0))
    except (TypeError, ValueError):
        gmin = 0.0
    try:
        gmax = float(props.get("max", 100))
    except (TypeError, ValueError):
        gmax = 100.0
    if gmax <= gmin:
        gmax = gmin + 100.0
    frac = 0.0 if val is None else max(0.0, min(1.0, (val - gmin) / (gmax - gmin)))
    try:
        thickness = max(2.0, float(props.get("thickness", 18)))
    except (TypeError, ValueError):
        thickness = 18.0
    try:
        start = float(props.get("start_angle", 135))
        end = float(props.get("end_angle", 405))
    except (TypeError, ValueError):
        start, end = 135.0, 405.0
    if end <= start:
        end = start + 360.0
    sweep = end - start
    style = str(props.get("style") or "arc").strip().lower()
    if style not in ("arc", "segments"):
        style = "arc"
    try:
        glow = max(0.0, float(props.get("glow") or 0.0))
    except (TypeError, ValueError):
        glow = 0.0
    triggered = _threshold_triggered(val, props)
    use_prism = _is_prism(props, "color") and not triggered
    track = _color_rgba(props.get("track"), "#1c222f")
    color = _threshold_color(val, props, props.get("color") or "#00e5ff")
    seg_n = 0
    if style == "segments":
        try:
            seg_n = max(4, min(72, int(props.get("segments") or 24)))
        except (TypeError, ValueError):
            seg_n = 24

    if style == "arc" and glow <= 0.0 and not use_prism:
        # Nhanh tuong thich nguoc 100%: ve y het ban cu.
        ckey = ("gauge_ring", W, H, style, start, end, sweep, frac, val is not None,
                thickness, track, color, use_prism, glow, seg_n)
        hit = _gauge_cache_get(ckey)
        if hit is not None:
            ring = hit.copy()
        else:
            scale = max(1, min(4, 1600 // max(W, H)))
            sw, sh = W * scale, H * scale
            ring = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
            rd = ImageDraw.Draw(ring, "RGBA")
            pad = 2 * scale
            outer = min(sw, sh) / 2.0 - pad
            outer = max(4 * scale, outer)
            bbox = (sw / 2.0 - outer, sh / 2.0 - outer, sw / 2.0 + outer, sh / 2.0 + outer)
            thick = max(1, int(round(min(thickness, outer * 1.4) * scale)))
            rd.arc(bbox, start, end, fill=track, width=thick)
            if val is not None and frac > 0:
                rd.arc(bbox, start, start + sweep * frac, fill=color, width=thick)
                r_mid = outer - thick / 2.0
                for ang in (start, start + sweep * frac):
                    a = math.radians(ang)
                    cx_a = sw / 2.0 + r_mid * math.cos(a)
                    cy_a = sh / 2.0 + r_mid * math.sin(a)
                    rr = thick / 2.0
                    rd.ellipse((cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr), fill=color)
            ring = ring.resize((W, H), Image.Resampling.LANCZOS)
            _gauge_cache_put(ckey, ring.copy())
    else:
        scale = 2
        sw, sh = W * scale, H * scale
        pad_px = max(2, int(math.ceil(glow * 1.4))) + 2
        pad_s = pad_px * scale
        outer = max(4.0 * scale, min(sw, sh) / 2.0 - pad_s)
        thick = max(1, int(round(min(thickness, outer / scale * 1.4) * scale)))
        inner = max(2.0, outer - thick)
        step = gap = 0.0
        active_n = -1
        if style == "segments":
            step = sweep / float(seg_n)
            gap = min(step * 0.34, max(1.6, step * 0.24))
            active_n = 0 if (val is None or frac <= 0.0) else max(1, int(round(frac * seg_n)))
        # Lop nen (track) khong phu thuoc so lieu voi kieu arc: nho ban da co gian.
        tkey = ("gauge_track", W, H, style, start, end, thickness, track, glow, seg_n, active_n)
        hit = _gauge_cache_get(tkey)
        if hit is not None:
            ring = hit.copy()
        else:
            track_layer = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
            td = ImageDraw.Draw(track_layer, "RGBA")
            if style == "segments":
                scx, scy = sw / 2.0, sh / 2.0
                for i in range(seg_n):
                    a0 = start + i * step + gap * 0.5
                    a1 = start + (i + 1) * step - gap * 0.5
                    if a1 <= a0:
                        a1 = a0 + 0.5
                    if i >= active_n:
                        poly = _sector_poly(scx, scy, outer, inner, a0, a1, steps=3)
                        td.polygon(poly, fill=track)
            else:
                bbox = (sw / 2.0 - outer, sh / 2.0 - outer, sw / 2.0 + outer, sh / 2.0 + outer)
                td.arc(bbox, start, end, fill=track, width=thick)
            ring = track_layer.resize((W, H), Image.Resampling.LANCZOS)
            _gauge_cache_put(tkey, ring.copy())
        # Lop dang chay (active) nho theo dung tham so ve; cache chi doc, khong bi sua.
        akey = ("gauge_act", W, H, style, start, end, sweep, frac, val is not None,
                thickness, glow, color, use_prism, seg_n)
        hit_act = _gauge_cache_get(akey)
        if hit_act is not None:
            act = hit_act
        else:
            active_layer = Image.new("RGBA", (sw, sh), (0, 0, 0, 0))
            ad = ImageDraw.Draw(active_layer, "RGBA")
            if style == "segments":
                scx, scy = sw / 2.0, sh / 2.0
                for i in range(seg_n):
                    a0 = start + i * step + gap * 0.5
                    a1 = start + (i + 1) * step - gap * 0.5
                    if a1 <= a0:
                        a1 = a0 + 0.5
                    if i < active_n:
                        poly = _sector_poly(scx, scy, outer, inner, a0, a1, steps=3)
                        scol = _prism_color_at(i / max(1, seg_n - 1)) if use_prism else color
                        ad.polygon(poly, fill=scol)
            else:
                bbox = (sw / 2.0 - outer, sh / 2.0 - outer, sw / 2.0 + outer, sh / 2.0 + outer)
                if val is not None and frac > 0.0:
                    if use_prism:
                        amask = Image.new("L", (sw, sh), 0)
                        amd = ImageDraw.Draw(amask)
                        amd.arc(bbox, start, start + sweep * frac, fill=255, width=thick)
                        r_mid = outer - thick / 2.0
                        for ang in (start, start + sweep * frac):
                            a = math.radians(ang)
                            cx_a = sw / 2.0 + r_mid * math.cos(a)
                            cy_a = sh / 2.0 + r_mid * math.sin(a)
                            rr = thick / 2.0
                            amd.ellipse((cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr), fill=255)
                        pimg = _make_prism_image(sw, sh, "horizontal", 255)
                        pimg.putalpha(amask)
                        active_layer = pimg
                    else:
                        ad.arc(bbox, start, start + sweep * frac, fill=color, width=thick)
                        r_mid = outer - thick / 2.0
                        for ang in (start, start + sweep * frac):
                            a = math.radians(ang)
                            cx_a = sw / 2.0 + r_mid * math.cos(a)
                            cy_a = sh / 2.0 + r_mid * math.sin(a)
                            rr = thick / 2.0
                            ad.ellipse((cx_a - rr, cy_a - rr, cx_a + rr, cy_a + rr), fill=color)
            act = active_layer.resize((W, H), Image.Resampling.LANCZOS)
            _gauge_cache_put(akey, act)
        if glow > 0.0 and val is not None and frac > 0.0:
            gl = act.filter(ImageFilter.GaussianBlur(radius=max(1.0, glow * 0.85)))
            ring.alpha_composite(gl)
        ring.alpha_composite(act)

    draw = ImageDraw.Draw(ring, "RGBA")
    cx, cy = W / 2.0, H / 2.0
    r_px = min(W, H) / 2.0
    show_value = bool(props.get("show_value", True))
    show_label = bool(props.get("show_label", True)) and bool(label)
    value_size = int(props.get("value_size") or 0)
    if value_size <= 0:
        value_size = int(max(12, r_px * 0.58))
    if use_prism:
        value_color = (244, 247, 252, 255)
    else:
        value_color = _threshold_color(val, props, props.get("color") or "#f4f7fc")
    # So o giua (co the co don vi)
    text = _format_number(val, props.get("decimals", 0), unit)
    if show_value:
        if show_label:
            vb = (int(cx - r_px * 0.66), int(cy - r_px * 0.44), int(r_px * 1.32), int(r_px * 0.68))
        else:
            vb = (int(cx - r_px * 0.68), int(cy - r_px * 0.46), int(r_px * 1.36), int(r_px * 0.92))
        _draw_text_block(
            draw,
            vb,
            text,
            font_name=str(props.get("font") or DEFAULT_NUM_FONT),
            size=value_size,
            color=value_color,
            align="center",
            valign="middle",
            min_size=8,
        )
    if show_label:
        lb = (int(cx - r_px * 0.64), int(cy + r_px * 0.28), int(r_px * 1.28), int(max(16, r_px * 0.22)))
        _draw_text_block(
            draw,
            lb,
            label,
            font_name=str(props.get("label_font") or DEFAULT_FONT),
            size=max(10, int(r_px * 0.14)),
            color=_color_rgba(props.get("label_color"), "#8491a6"),
            align="center",
            valign="middle",
            min_size=8,
        )
    return ring


def _skew_box_poly(x0: float, y0: float, x1: float, y1: float, skew: int) -> list[tuple[float, float]]:
    if skew >= 0:
        return [(x0 + skew, y0), (x1, y0), (x1 - skew, y1), (x0, y1)]
    s = -skew
    return [(x0, y0), (x1 - s, y0), (x1, y1), (x0 + s, y1)]


def _draw_bar(layer: Image.Image, wd: dict[str, Any], data: dict[str, Any], labels: dict[str, str] | None = None) -> None:
    W, H = layer.size
    draw = ImageDraw.Draw(layer, "RGBA")
    props = wd.get("props") or {}
    src = str(props.get("source") or "")
    raw = data.get(src)
    val = _to_float(raw)
    unit = _widget_unit(props, raw, src)
    label = _widget_label(props, src, labels)
    try:
        bmin = float(props.get("min", 0))
    except (TypeError, ValueError):
        bmin = 0.0
    try:
        bmax = float(props.get("max", 100))
    except (TypeError, ValueError):
        bmax = 100.0
    if bmax <= bmin:
        bmax = bmin + 100.0
    frac = 0.0 if val is None else max(0.0, min(1.0, (val - bmin) / (bmax - bmin)))
    show_label = bool(props.get("show_label", True)) and bool(label)
    show_value = bool(props.get("show_value", True))
    label_size = int(props.get("label_size") or 14)
    value_size = int(props.get("value_size") or 20)
    vertical = str(props.get("direction") or "horizontal").lower() == "vertical"
    triggered = _threshold_triggered(val, props)
    use_prism = _is_prism(props, "color") and not triggered
    row_h = 0
    if show_label or show_value:
        row_h = int(max(label_size, value_size) * 1.35) + 4
        row_h = min(row_h, max(1, int(H * 0.55)))
        if use_prism:
            txt_color = (244, 247, 252, 255)
        else:
            txt_color = _threshold_color(val, props, props.get("color") or "#f4f7fc")
        if show_label:
            lw_box = int(W * 0.60) if show_value else W
            _draw_text_block(
                draw,
                (0, 0, lw_box, row_h),
                label,
                font_name=str(props.get("label_font") or DEFAULT_FONT),
                size=label_size,
                color=_color_rgba(props.get("label_color"), "#8491a6"),
                align="left",
                valign="middle",
            )
        if show_value:
            text = _format_number(val, props.get("decimals", 0), unit)
            vx = int(W * 0.62) if show_label else 0
            _draw_text_block(
                draw,
                (vx, 0, max(1, W - vx), row_h),
                text,
                font_name=str(props.get("font") or DEFAULT_NUM_FONT),
                size=value_size,
                color=txt_color,
                align="right",
                valign="middle",
            )
    track = _color_rgba(props.get("track"), "#1c222f")
    color = _threshold_color(val, props, props.get("color") or "#00e5ff")
    radius = max(0, int(props.get("radius", 8)))
    style = str(props.get("style") or "solid").strip().lower()
    if style not in ("solid", "segments"):
        style = "solid"
    try:
        skew = int(props.get("skew") or 0)
    except (TypeError, ValueError):
        skew = 0
    try:
        thick = float(props.get("thickness") or 0)
    except (TypeError, ValueError):
        thick = 0.0

    # Nhanh tuong thich nguoc 100%
    if style == "solid" and skew == 0 and not use_prism:
        if vertical:
            top = row_h
            bh = max(1, H - top)
            bw = int(thick) if thick > 0 else W
            bw = max(2, min(W, bw))
            bx = (W - bw) // 2
            rr = max(0, min(radius, bw // 2, bh // 2))
            draw.rounded_rectangle((bx, top, bx + bw, top + bh), radius=rr, fill=track)
            fh = max(0, int(round(bh * frac)))
            if fh > 0:
                draw.rounded_rectangle((bx, top + bh - fh, bx + bw, top + bh), radius=min(rr, fh // 2), fill=color)
        else:
            by = row_h
            bh = max(1, H - by)
            bar_h = int(thick) if thick > 0 else bh
            bar_h = max(2, min(bh, bar_h))
            by = by + (bh - bar_h) // 2
            rr = max(0, min(radius, bar_h // 2, W // 2))
            draw.rounded_rectangle((0, by, W - 1, by + bar_h), radius=rr, fill=track)
            fw = max(0, int(round(W * frac)))
            if fw > 0:
                draw.rounded_rectangle((0, by, fw - 1, by + bar_h), radius=min(rr, fw // 2, bar_h // 2), fill=color)
        return

    if vertical:
        top = row_h
        bh = max(1, H - top)
        bw = int(thick) if thick > 0 else W
        bw = max(2, min(W, bw))
        bx = (W - bw) // 2
        if style == "segments":
            try:
                seg_n = max(2, min(60, int(props.get("segments") or 16)))
            except (TypeError, ValueError):
                seg_n = 16
            gap = max(2, min(4, bh // max(1, seg_n * 4)))
            seg_h = max(1.0, (bh - gap * (seg_n - 1)) / float(seg_n))
            active_n = 0 if (val is None or frac <= 0.0) else max(1, int(round(frac * seg_n)))
            for i in range(seg_n):
                sy1 = top + bh - i * (seg_h + gap)
                sy0 = sy1 - seg_h
                scol = (_prism_color_at(i / max(1, seg_n - 1)) if use_prism else color) if i < active_n else track
                draw.rounded_rectangle((bx, sy0, bx + bw, sy1), radius=min(radius, bw // 2, int(seg_h // 2)), fill=scol)
        else:
            rr = max(0, min(radius, bw // 2, bh // 2))
            draw.rounded_rectangle((bx, top, bx + bw, top + bh), radius=rr, fill=track)
            fh = max(0, int(round(bh * frac)))
            if fh > 0:
                if use_prism:
                    fmask = Image.new("L", (W, H), 0)
                    ImageDraw.Draw(fmask).rounded_rectangle(
                        (bx, top + bh - fh, bx + bw, top + bh), radius=min(rr, fh // 2), fill=255
                    )
                    pimg = Image.new("RGBA", (W, H), (0, 0, 0, 0))
                    pimg.paste(_make_prism_image(bw, bh, "vertical", 255), (bx, top))
                    pimg.putalpha(fmask)
                    layer.alpha_composite(pimg)
                else:
                    draw.rounded_rectangle((bx, top + bh - fh, bx + bw, top + bh), radius=min(rr, fh // 2), fill=color)
        return

    # Thanh ngang (segments / skew / prism)
    by = row_h
    bh = max(1, H - by)
    bar_h = int(thick) if thick > 0 else bh
    bar_h = max(2, min(bh, bar_h))
    by = by + (bh - bar_h) // 2
    s = max(-min(bar_h, W // 4), min(min(bar_h, W // 4), skew))
    if style == "segments":
        try:
            seg_n = max(2, min(60, int(props.get("segments") or 16)))
        except (TypeError, ValueError):
            seg_n = 16
        span = max(seg_n * 2, W - 1 - abs(s))
        gap = max(2, min(4, span // max(1, seg_n * 4)))
        seg_w = max(1.0, (span - gap * (seg_n - 1)) / float(seg_n))
        active_n = 0 if (val is None or frac <= 0.0) else max(1, int(round(frac * seg_n)))
        for i in range(seg_n):
            sx0 = i * (seg_w + gap)
            sx1 = sx0 + seg_w + abs(s)
            scol = (_prism_color_at(i / max(1, seg_n - 1)) if use_prism else color) if i < active_n else track
            if s != 0:
                draw.polygon(_skew_box_poly(sx0, by, sx1, by + bar_h, s), fill=scol)
            else:
                rr = max(0, min(radius, int(seg_w // 3), bar_h // 3))
                draw.rounded_rectangle((sx0, by, sx0 + seg_w, by + bar_h), radius=rr, fill=scol)
        return

    # Solid voi skew va/hoac prism
    if s != 0:
        draw.polygon(_skew_box_poly(0, by, W - 1, by + bar_h, s), fill=track)
        if frac > 0.0:
            span = max(1, W - 1 - abs(s))
            fx1 = min(W - 1, max(abs(s) + 1, int(round(span * frac)) + abs(s)))
            fpoly = _skew_box_poly(0, by, fx1, by + bar_h, s)
            if use_prism:
                fmask = Image.new("L", (W, H), 0)
                ImageDraw.Draw(fmask).polygon(fpoly, fill=255)
                pimg = Image.new("RGBA", (W, H), (0, 0, 0, 0))
                pimg.paste(_make_prism_image(W, bar_h + 1, "horizontal", 255), (0, by))
                pimg.putalpha(fmask)
                layer.alpha_composite(pimg)
            else:
                draw.polygon(fpoly, fill=color)
    else:
        rr = max(0, min(radius, bar_h // 2, W // 2))
        draw.rounded_rectangle((0, by, W - 1, by + bar_h), radius=rr, fill=track)
        fw = max(0, int(round(W * frac)))
        if fw > 0:
            fmask = Image.new("L", (W, H), 0)
            ImageDraw.Draw(fmask).rounded_rectangle(
                (0, by, fw - 1, by + bar_h), radius=min(rr, fw // 2, bar_h // 2), fill=255
            )
            pimg = Image.new("RGBA", (W, H), (0, 0, 0, 0))
            pimg.paste(_make_prism_image(W, bar_h + 1, "horizontal", 255), (0, by))
            pimg.putalpha(fmask)
            layer.alpha_composite(pimg)


def _draw_graph(layer: Image.Image, wd: dict[str, Any], data: dict[str, Any], history: Any, labels: dict[str, str] | None = None) -> None:
    W, H = layer.size
    draw = ImageDraw.Draw(layer, "RGBA")
    props = wd.get("props") or {}
    src = str(props.get("source") or "")
    raw = data.get(src)
    val = _to_float(raw)
    unit = _widget_unit(props, raw, src)
    label = _widget_label(props, src, labels)
    label_size = int(props.get("label_size") or 14)
    value_size = int(props.get("value_size") or 18)
    show_label = bool(props.get("show_label", True)) and bool(label)
    show_value = bool(props.get("show_value", True))
    row_h = 0
    if show_label or show_value:
        row_h = int(max(label_size, value_size) * 1.35) + 4
        row_h = min(row_h, max(1, int(H * 0.4)))
        if show_label:
            lw_box = int(W * 0.60) if show_value else W
            _draw_text_block(
                draw,
                (0, 0, lw_box, row_h),
                label,
                font_name=str(props.get("label_font") or DEFAULT_FONT),
                size=label_size,
                color=_color_rgba(props.get("label_color"), "#8491a6"),
                align="left",
                valign="middle",
            )
        if show_value:
            text = _format_number(val, props.get("decimals", 1), unit)
            vx = int(W * 0.62) if show_label else 0
            _draw_text_block(
                draw,
                (vx, 0, max(1, W - vx), row_h),
                text,
                font_name=str(props.get("font") or DEFAULT_NUM_FONT),
                size=value_size,
                color=_threshold_color(val, props, props.get("color") or "#f4f7fc"),
                align="right",
                valign="middle",
            )
    vals = _history_values(history, src)
    try:
        seconds = max(2, min(HISTORY_SECONDS, int(props.get("seconds") or 60)))
    except (TypeError, ValueError):
        seconds = 60
    vals = vals[-seconds:]
    nums = [v for v in vals if isinstance(v, (int, float)) and math.isfinite(v)]
    if bool(props.get("auto_range", True)):
        if nums:
            lo, hi = float(min(nums)), float(max(nums))
            if hi - lo < 1e-6:
                pad = max(1.0, abs(hi) * 0.1)
            else:
                pad = (hi - lo) * 0.1
            lo -= pad
            hi += pad
        else:
            lo, hi = 0.0, 100.0
    else:
        try:
            lo = float(props.get("min", 0))
            hi = float(props.get("max", 100))
        except (TypeError, ValueError):
            lo, hi = 0.0, 100.0
        if hi <= lo:
            hi = lo + 1.0
    # vung ve
    left = 2
    right = max(left + 1, W - 2)
    top = row_h + 2
    bottom = max(top + 1, H - 2)
    pw = max(1, right - left)
    ph = max(1, bottom - top)
    grid_on = bool(props.get("grid", True))
    if grid_on:
        grid_col = (62, 73, 94, 70)
        for i in range(1, 4):
            gy = top + int(ph * i / 4)
            draw.line((left, gy, right, gy), fill=grid_col, width=1)
    if not vals:
        _draw_text_block(
            draw,
            (left, top, pw, ph),
            "Chưa có dữ liệu",
            font_name=DEFAULT_FONT,
            size=16,
            color=(132, 145, 166, 255),
            align="center",
            valign="middle",
        )
        return
    n = len(vals)
    total_slots = max(seconds, n)
    points: list[tuple[float, float] | None] = []
    for i, v in enumerate(vals):
        if not isinstance(v, (int, float)) or not math.isfinite(v):
            points.append(None)
            continue
        x = left + ((total_slots - n + i) / max(1, total_slots - 1)) * pw
        y = bottom - ((float(v) - lo) / (hi - lo)) * ph
        y = max(top, min(bottom, y))
        points.append((x, y))
    color = _threshold_color(val, props, props.get("color") or "#00e5ff")
    if bool(props.get("fill", True)):
        try:
            fa = max(0, min(255, int(props.get("fill_alpha", 60))))
        except (TypeError, ValueError):
            fa = 60
        fill_col = (color[0], color[1], color[2], fa)
        # to tung doan lien nhau, bo qua nut None
        seg: list[tuple[float, float]] = []
        for p in points + [None]:
            if p is None:
                if len(seg) >= 2:
                    poly = [(seg[0][0], bottom)] + seg + [(seg[-1][0], bottom)]
                    draw.polygon(poly, fill=fill_col)
                seg = []
            else:
                seg.append(p)
    lw = max(1, int(props.get("line_width", 3)))
    glow = max(0, int(props.get("glow") or 0))
    if glow > 0:
        glow_layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        gd = ImageDraw.Draw(glow_layer, "RGBA")
        glow_col = (color[0], color[1], color[2], 190)
        seg_g: list[tuple[float, float]] = []
        for p in points + [None]:
            if p is None:
                if len(seg_g) >= 2:
                    gd.line(seg_g, fill=glow_col, width=lw + glow, joint="curve")
                elif len(seg_g) == 1:
                    px, py = seg_g[0]
                    r = lw + glow // 2
                    gd.ellipse((px - r, py - r, px + r, py + r), fill=glow_col)
                seg_g = []
            else:
                seg_g.append(p)
        glow_layer = glow_layer.filter(ImageFilter.GaussianBlur(radius=max(1.5, glow * 0.9)))
        layer.alpha_composite(glow_layer)
        draw = ImageDraw.Draw(layer, "RGBA")
    seg: list[tuple[float, float]] = []
    for p in points + [None]:
        if p is None:
            if len(seg) >= 2:
                draw.line(seg, fill=color, width=lw, joint="curve")
            elif len(seg) == 1:
                px, py = seg[0]
                draw.ellipse((px - lw, py - lw, px + lw, py + lw), fill=color)
            seg = []
        else:
            seg.append(p)


def _clock_text(wd: dict[str, Any], t: float) -> str:
    props = wd.get("props") or {}
    fmt = str(props.get("format") or "%H:%M")
    try:
        return datetime.fromtimestamp(float(t)).strftime(fmt)
    except Exception:
        try:
            return datetime.fromtimestamp(float(t)).isoformat(timespec="seconds")
        except Exception:
            return str(t)


def _draw_clock(layer: Image.Image, wd: dict[str, Any], t: float) -> None:
    W, H = layer.size
    draw = ImageDraw.Draw(layer, "RGBA")
    props = wd.get("props") or {}
    label = str(props.get("label") or "")
    show_label = bool(props.get("show_label", False)) and bool(label)
    align = str(props.get("align") or "left")
    valign = str(props.get("valign") or "middle")
    label_size = int(props.get("label_size") or 14)
    size = int(props.get("size") or 64)
    label_h = 0
    if show_label:
        label_h = min(H, max(int(label_size * 1.4), 16))
        _draw_text_block(
            draw,
            (0, 0, W, label_h),
            label,
            font_name=str(props.get("label_font") or DEFAULT_FONT),
            size=label_size,
            color=_color_rgba(props.get("label_color"), "#8491a6"),
            align=align,
            valign="top",
        )
    _draw_text_block(
        draw,
        (0, label_h, W, max(1, H - label_h)),
        _clock_text(wd, t),
        font_name=str(props.get("font") or DEFAULT_NUM_FONT),
        size=size,
        color=_color_rgba(props.get("color"), "#f4f7fc"),
        align=align,
        valign=valign,
    )


def _draw_image_widget(layer: Image.Image, wd: dict[str, Any], t: float) -> None:
    W, H = layer.size
    props = wd.get("props") or {}
    path = resolve_path(props.get("path") or props.get("file") or props.get("value"))
    if not path:
        return
    media = _load_media(path)
    if not media:
        return
    frames = media.get("frames") or []
    if not frames:
        return
    idx = gif_frame_index(media, t) if len(frames) > 1 else 0
    im = _fit_rgba(frames[idx], (W, H), str(props.get("fit") or "contain"))
    try:
        opacity = int(props.get("opacity", 100))
    except (TypeError, ValueError):
        opacity = 100
    opacity = max(0, min(100, opacity))
    if opacity < 100:
        a = im.getchannel("A").point(lambda v: int(v * opacity / 100.0))
        im.putalpha(a)
    radius = max(0, int(props.get("radius") or 0))
    if radius > 0:
        mask = Image.new("L", (W, H), 0)
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, W - 1, H - 1), radius=min(radius, W // 2, H // 2), fill=255)
        im.putalpha(ImageChops.multiply(im.getchannel("A"), mask))
    layer.alpha_composite(im, (0, 0))


_RECT_CACHE: OrderedDict[tuple, tuple[Image.Image, int]] = OrderedDict()
_RECT_CACHE_LOCK = threading.Lock()
_RECT_CACHE_MAX = 64

_BG_FIT_CACHE: OrderedDict[tuple, Image.Image] = OrderedDict()
_BG_FIT_LOCK = threading.Lock()
_BG_FIT_MAX = 8


def clear_rect_cache() -> None:
    """Xoa cache lop rect tinh (huu ich cho test)."""
    with _RECT_CACHE_LOCK:
        _RECT_CACHE.clear()


def _rect_polygon_points(
    W: int,
    H: int,
    chamfer: int,
    chamfer_corners: str = "all",
    skew: int = 0,
) -> list[tuple[float, float]]:
    """Dinh da giac cua rect co vat goc (theo chamfer_corners) va/hoac xo ngang (skew)."""
    max_s = max(0, W // 2 - 1)
    s = max(-max_s, min(max_s, int(skew)))
    if s > 0:
        corners = [(float(s), 0.0), (float(W - 1), 0.0), (float(W - 1 - s), float(H - 1)), (0.0, float(H - 1))]
    elif s < 0:
        corners = [(0.0, 0.0), (float(W - 1 + s), 0.0), (float(W - 1), float(H - 1)), (float(-s), float(H - 1))]
    else:
        corners = [(0.0, 0.0), (float(W - 1), 0.0), (float(W - 1), float(H - 1)), (0.0, float(H - 1))]
    if chamfer <= 0:
        return corners
    cmap = {
        "all": {0, 1, 2, 3},
        "tl_br": {0, 2},
        "tr_bl": {1, 3},
        "tr": {1},
        "bl": {3},
    }
    active = cmap.get(str(chamfer_corners or "all").strip().lower(), {0, 1, 2, 3})
    if s == 0 and active == {0, 1, 2, 3}:
        c = min(chamfer, W // 2, H // 2)
        return [
            (c, 0),
            (W - 1 - c, 0),
            (W - 1, c),
            (W - 1, H - 1 - c),
            (W - 1 - c, H - 1),
            (c, H - 1),
            (0, H - 1 - c),
            (0, c),
        ]
    c_base = min(float(chamfer), float(W // 2), float(H // 2))
    pts: list[tuple[float, float]] = []
    for i in range(4):
        p = corners[i]
        if i not in active:
            pts.append(p)
            continue
        p_prev = corners[(i - 1) % 4]
        p_next = corners[(i + 1) % 4]
        dx1, dy1 = p_prev[0] - p[0], p_prev[1] - p[1]
        l1 = math.hypot(dx1, dy1)
        dx2, dy2 = p_next[0] - p[0], p_next[1] - p[1]
        l2 = math.hypot(dx2, dy2)
        c1 = min(c_base, l1 * 0.45) if l1 > 0 else 0.0
        c2 = min(c_base, l2 * 0.45) if l2 > 0 else 0.0
        if l1 > 0:
            pts.append((p[0] + dx1 / l1 * c1, p[1] + dy1 / l1 * c1))
        if l2 > 0:
            pts.append((p[0] + dx2 / l2 * c2, p[1] + dy2 / l2 * c2))
    return pts


def _draw_rect_pattern(
    W: int,
    H: int,
    pattern: str,
    color: tuple[int, int, int, int],
    palpha: int,
    spacing: int,
) -> Image.Image:
    """Tao lop hoa tiet RGBA (stripes / hex / grid / brushed) kich thuoc (W, H)."""
    W = max(1, int(W))
    H = max(1, int(H))
    pa = max(0, min(255, int(palpha)))
    sp = max(4, min(128, int(spacing or 14)))
    col = (color[0], color[1], color[2], pa)
    if pa <= 0:
        return Image.new("RGBA", (W, H), (0, 0, 0, 0))

    if pattern == "stripes":
        if _np is not None:
            ix = _np.arange(W, dtype=_np.int32)[None, :]
            iy = _np.arange(H, dtype=_np.int32)[:, None]
            mask = ((ix + iy) % sp) < 2
            arr = _np.zeros((H, W, 4), dtype=_np.uint8)
            arr[mask] = col
            return Image.fromarray(arr, "RGBA")
        im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        d = ImageDraw.Draw(im, "RGBA")
        for off in range(-H, W + H, sp):
            d.line([(off, 0), (off - H, H)], fill=col, width=2)
        return im

    if pattern == "grid":
        if _np is not None:
            ix = _np.arange(W, dtype=_np.int32)[None, :]
            iy = _np.arange(H, dtype=_np.int32)[:, None]
            mask = ((ix % sp) == 0) | ((iy % sp) == 0)
            arr = _np.zeros((H, W, 4), dtype=_np.uint8)
            arr[mask] = col
            return Image.fromarray(arr, "RGBA")
        im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        d = ImageDraw.Draw(im, "RGBA")
        for x in range(0, W, sp):
            d.line([(x, 0), (x, H - 1)], fill=col, width=1)
        for y in range(0, H, sp):
            d.line([(0, y), (W - 1, y)], fill=col, width=1)
        return im

    if pattern == "brushed":
        if _np is not None:
            iy = _np.arange(H, dtype=_np.float32)[:, None]
            scale = 14.0 / float(sp)
            wave = (
                0.5
                + 0.28 * _np.sin(iy * 1.9 * scale)
                + 0.14 * _np.sin(iy * 5.3 * scale + 0.7)
                + 0.08 * _np.sin(iy * 12.7 * scale + 1.9)
            )
            a_row = _np.clip(wave * float(pa), 0, 255).astype(_np.uint8)
            arr = _np.empty((H, W, 4), dtype=_np.uint8)
            arr[:, :, 0] = col[0]
            arr[:, :, 1] = col[1]
            arr[:, :, 2] = col[2]
            arr[:, :, 3] = a_row
            return Image.fromarray(arr, "RGBA")
        im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        d = ImageDraw.Draw(im, "RGBA")
        step = max(2, sp // 4)
        for y in range(0, H, step):
            d.line([(0, y), (W - 1, y)], fill=col, width=1)
        return im

    if pattern == "hex":
        # Ve 1 o luoi luc giac lap lai roi dan len (W, H) -> rat nhanh
        r = max(6.0, float(sp) * 0.65)
        dx = r * 1.5
        dy = r * math.sqrt(3.0)
        tw = max(4, int(round(dx * 2.0)))
        th = max(4, int(round(dy)))
        tile = Image.new("RGBA", (tw, th), (0, 0, 0, 0))
        td = ImageDraw.Draw(tile, "RGBA")
        centers = [
            (0.0, 0.0),
            (0.0, dy),
            (dx, dy * 0.5),
            (dx * 2.0, 0.0),
            (dx * 2.0, dy),
        ]
        for hcx, hcy in centers:
            hpts = [
                (hcx + r * math.cos(math.radians(60 * k)), hcy + r * math.sin(math.radians(60 * k)))
                for k in range(6)
            ]
            td.polygon(hpts, outline=col)
        im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        for ty in range(0, H, th):
            for tx in range(0, W, tw):
                im.paste(tile, (tx, ty))
        return im

    return Image.new("RGBA", (W, H), (0, 0, 0, 0))


def _rect_cache_key(W: int, H: int, props: dict[str, Any]) -> tuple:
    return (
        int(W),
        int(H),
        str(props.get("fill") or "#0b0e15"),
        str(props.get("fill2") or ""),
        str(props.get("gradient") or "none").strip().lower(),
        int(props.get("alpha", 180)) if _to_float(props.get("alpha", 180)) is not None else 180,
        max(0, int(props.get("radius") or 0)),
        max(0, int(props.get("chamfer") or 0)),
        str(props.get("chamfer_corners") or "all").strip().lower(),
        int(props.get("skew") or 0),
        str(props.get("outline") or ""),
        int(props.get("border_width", 1)) if _to_float(props.get("border_width", 1)) is not None else 1,
        round(max(0.0, float(props.get("glow") or 0.0)), 2),
        str(props.get("pattern") or "none").strip().lower(),
        str(props.get("pattern_color") or "#ffffff"),
        int(props.get("pattern_alpha", 18)) if _to_float(props.get("pattern_alpha", 18)) is not None else 18,
        int(props.get("pattern_spacing", 14)) if _to_float(props.get("pattern_spacing", 14)) is not None else 14,
        str(props.get("accent_line") or "none").strip().lower(),
        str(props.get("accent_color") or "#ff0a2b"),
    )


def _build_rect_layer(W: int, H: int, props: dict[str, Any]) -> tuple[Image.Image, int]:
    fill_raw = props.get("fill")
    fill = _color_rgba(fill_raw, "#0b0e15")
    try:
        alpha = int(props.get("alpha", 180))
    except (TypeError, ValueError):
        alpha = 180
    alpha = max(0, min(255, alpha))
    radius = max(0, int(props.get("radius") or 0))
    chamfer = max(0, int(props.get("chamfer") or 0))
    chamfer_corners = str(props.get("chamfer_corners") or "all").strip().lower()
    if chamfer_corners not in ("all", "tl_br", "tr_bl", "tr", "bl"):
        chamfer_corners = "all"
    try:
        skew = int(props.get("skew") or 0)
    except (TypeError, ValueError):
        skew = 0
    fill2_raw = str(props.get("fill2") or "").strip()
    gradient = str(props.get("gradient") or "none").strip().lower()
    if gradient not in ("none", "horizontal", "vertical", "diagonal"):
        gradient = "none"
    pattern = str(props.get("pattern") or "none").strip().lower()
    if pattern not in ("none", "stripes", "hex", "grid", "brushed"):
        pattern = "none"
    outline = props.get("outline")
    has_outline = bool(outline and str(outline).strip())
    try:
        bw = int(props.get("border_width", 1))
    except (TypeError, ValueError):
        bw = 1
    try:
        glow = max(0.0, float(props.get("glow") or 0.0))
    except (TypeError, ValueError):
        glow = 0.0
    accent_line = str(props.get("accent_line") or "none").strip().lower()
    if accent_line not in ("none", "top", "bottom", "left"):
        accent_line = "none"
    accent_color_raw = str(props.get("accent_color") or "#ff0a2b").strip()

    # Nhanh tuong thich nguoc 100% khi khong dung prop moi
    plain_legacy = (
        skew == 0
        and gradient == "none"
        and not _is_prism_str(fill_raw)
        and pattern == "none"
        and glow <= 0.0
        and accent_line == "none"
        and not _is_prism_str(outline)
        and (chamfer == 0 or chamfer_corners == "all")
    )
    if plain_legacy:
        layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        draw = ImageDraw.Draw(layer, "RGBA")
        if chamfer > 0:
            c = min(chamfer, W // 2, H // 2)
            pts = [
                (c, 0),
                (W - 1 - c, 0),
                (W - 1, c),
                (W - 1, H - 1 - c),
                (W - 1 - c, H - 1),
                (c, H - 1),
                (0, H - 1 - c),
                (0, c),
            ]
            if alpha > 0:
                draw.polygon(pts, fill=(fill[0], fill[1], fill[2], alpha))
            if has_outline and bw > 0:
                oc = _color_rgba(outline, "#3e495e")
                draw.polygon(pts, outline=oc, width=max(1, bw))
        else:
            rr = min(radius, W // 2, H // 2)
            if alpha > 0:
                draw.rounded_rectangle((0, 0, W - 1, H - 1), radius=rr, fill=(fill[0], fill[1], fill[2], alpha))
            if has_outline and bw > 0:
                oc = _color_rgba(outline, "#3e495e")
                draw.rounded_rectangle((0, 0, W - 1, H - 1), radius=rr, outline=oc, width=max(1, bw))
        return layer, 0

    # Duong ve nang cao (co chamfer_corners / skew / gradient / pattern / glow / accent_line)
    use_poly = chamfer > 0 or skew != 0
    poly_pts = _rect_polygon_points(W, H, chamfer, chamfer_corners, skew) if use_poly else []
    rr = min(radius, W // 2, H // 2)

    mask = Image.new("L", (W, H), 0)
    md = ImageDraw.Draw(mask)
    if use_poly:
        md.polygon(poly_pts, fill=255)
    else:
        md.rounded_rectangle((0, 0, W - 1, H - 1), radius=rr, fill=255)

    shape = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    if alpha > 0:
        if _is_prism_str(fill_raw):
            gdir = gradient if gradient != "none" else "horizontal"
            gimg = _make_prism_image(W, H, gdir, alpha)
            gimg.putalpha(ImageChops.multiply(gimg.getchannel("A"), mask))
            shape.alpha_composite(gimg)
        elif gradient != "none" and fill2_raw:
            c2 = _color_rgba(fill2_raw, "#141824")
            gimg = _make_linear_gradient(W, H, fill, c2, gradient, alpha)
            gimg.putalpha(ImageChops.multiply(gimg.getchannel("A"), mask))
            shape.alpha_composite(gimg)
        else:
            sd = ImageDraw.Draw(shape, "RGBA")
            fcol = (fill[0], fill[1], fill[2], alpha)
            if use_poly:
                sd.polygon(poly_pts, fill=fcol)
            else:
                sd.rounded_rectangle((0, 0, W - 1, H - 1), radius=rr, fill=fcol)

    # Hoa tiet chi ve ben trong hinh (cat theo mask)
    if pattern != "none":
        pcol = _color_rgba(props.get("pattern_color"), "#ffffff")
        try:
            palpha = int(props.get("pattern_alpha", 18))
        except (TypeError, ValueError):
            palpha = 18
        try:
            pspacing = int(props.get("pattern_spacing", 14))
        except (TypeError, ValueError):
            pspacing = 14
        pat = _draw_rect_pattern(W, H, pattern, pcol, palpha, pspacing)
        pat.putalpha(ImageChops.multiply(pat.getchannel("A"), mask))
        shape.alpha_composite(pat)

    # Vach nhan "tech line" day 3-4 px, dai ~30% canh, cat trong mask
    if accent_line != "none" and accent_color_raw:
        ac_layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        bar_t = 4
        if accent_line == "top":
            ln = max(12, int(round(W * 0.30)))
            x0 = max(0, skew if skew > 0 else 0) + (chamfer if (chamfer > 0 and chamfer_corners in ("all", "tl_br")) else 0)
            x1 = min(W - 1, x0 + ln)
            box_ac = (x0, 0, max(x0 + 1, x1), min(H, bar_t))
        elif accent_line == "bottom":
            ln = max(12, int(round(W * 0.30)))
            right_off = max(0, skew if skew > 0 else 0) + (chamfer if (chamfer > 0 and chamfer_corners in ("all", "tl_br")) else 0)
            x1 = max(1, W - right_off)
            x0 = max(0, x1 - ln)
            box_ac = (x0, max(0, H - bar_t), x1, H)
        else:  # left
            ln = max(12, int(round(H * 0.30)))
            y0 = chamfer if (chamfer > 0 and chamfer_corners in ("all", "tl_br")) else 0
            y1 = min(H, y0 + ln)
            box_ac = (0, y0, min(W, bar_t), max(y0 + 1, y1))
        if _is_prism_str(accent_color_raw):
            bw_a = max(1, box_ac[2] - box_ac[0])
            bh_a = max(1, box_ac[3] - box_ac[1])
            pdir = "vertical" if accent_line == "left" else "horizontal"
            ac_layer.paste(_make_prism_image(bw_a, bh_a, pdir, 255), (box_ac[0], box_ac[1]))
        else:
            ac_col = _color_rgba(accent_color_raw, "#ff0a2b")
            ImageDraw.Draw(ac_layer, "RGBA").rectangle(box_ac, fill=ac_col)
        ac_layer.putalpha(ImageChops.multiply(ac_layer.getchannel("A"), mask))
        shape.alpha_composite(ac_layer)

    pad = int(math.ceil(glow * 2.2)) if (glow > 0.0 and has_outline and bw > 0) else 0
    out = Image.new("RGBA", (W + 2 * pad, H + 2 * pad), (0, 0, 0, 0))
    shifted_pts = [(px + pad, py + pad) for px, py in poly_pts] if use_poly else []

    if pad > 0 and has_outline and bw > 0:
        gl = Image.new("RGBA", out.size, (0, 0, 0, 0))
        gd = ImageDraw.Draw(gl, "RGBA")
        if _is_prism_str(outline):
            gmask = Image.new("L", out.size, 0)
            gmd = ImageDraw.Draw(gmask)
            if use_poly:
                gmd.polygon(shifted_pts, outline=255, width=max(2, bw + 2))
            else:
                gmd.rounded_rectangle((pad, pad, pad + W - 1, pad + H - 1), radius=rr, outline=255, width=max(2, bw + 2))
            pimg = _make_prism_image(out.width, out.height, "horizontal", 210)
            pimg.putalpha(gmask)
            gl = pimg
        else:
            oc = _color_rgba(outline, "#3e495e")
            gcol = (oc[0], oc[1], oc[2], min(215, oc[3]))
            if use_poly:
                gd.polygon(shifted_pts, outline=gcol, width=max(2, bw + 2))
            else:
                gd.rounded_rectangle((pad, pad, pad + W - 1, pad + H - 1), radius=rr, outline=gcol, width=max(2, bw + 2))
        gl = gl.filter(ImageFilter.GaussianBlur(radius=max(1.0, glow * 0.85)))
        out.alpha_composite(gl)

    out.alpha_composite(shape, (pad, pad))

    if has_outline and bw > 0:
        if _is_prism_str(outline):
            omask = Image.new("L", out.size, 0)
            omd = ImageDraw.Draw(omask)
            if use_poly:
                omd.polygon(shifted_pts, outline=255, width=max(1, bw))
            else:
                omd.rounded_rectangle((pad, pad, pad + W - 1, pad + H - 1), radius=rr, outline=255, width=max(1, bw))
            pimg = _make_prism_image(out.width, out.height, "horizontal", 255)
            pimg.putalpha(omask)
            out.alpha_composite(pimg)
        else:
            od = ImageDraw.Draw(out, "RGBA")
            oc = _color_rgba(outline, "#3e495e")
            if use_poly:
                od.polygon(shifted_pts, outline=oc, width=max(1, bw))
            else:
                od.rounded_rectangle((pad, pad, pad + W - 1, pad + H - 1), radius=rr, outline=oc, width=max(1, bw))

    return out, pad


def _get_rect_layer(W: int, H: int, props: dict[str, Any]) -> tuple[Image.Image, int]:
    """Lay lop rect tu cache LRU (toi da 64 muc) theo (kich thuoc, props)."""
    key = _rect_cache_key(W, H, props)
    with _RECT_CACHE_LOCK:
        hit = _RECT_CACHE.get(key)
        if hit is not None:
            _RECT_CACHE.move_to_end(key)
            return hit
    built = _build_rect_layer(W, H, props)
    with _RECT_CACHE_LOCK:
        _RECT_CACHE[key] = built
        while len(_RECT_CACHE) > _RECT_CACHE_MAX:
            _RECT_CACHE.popitem(last=False)
    return built


def _draw_rect_layer(layer: Image.Image, wd: dict[str, Any]) -> None:
    W, H = layer.size
    props = wd.get("props") or {}
    img, pad = _get_rect_layer(W, H, props)
    if pad == 0 and img.size == (W, H):
        layer.alpha_composite(img, (0, 0))
    else:
        layer.alpha_composite(img.crop((pad, pad, pad + W, pad + H)), (0, 0))


# ---------------------------------------------------------------- background ----
def _resolve_media_frames(bg: dict[str, Any], t: float) -> Image.Image | None:
    btype = bg.get("type")
    if btype not in ("image", "gif"):
        return None
    path = resolve_path(bg.get("value"))
    if not path:
        return None
    media = _load_media(path)
    if not media or not media.get("frames"):
        return None
    frames = media["frames"]
    idx = gif_frame_index(media, t) if (btype == "gif" and len(frames) > 1) else 0
    return frames[idx]


_VIDEO_PREVIEW_CACHE: OrderedDict[str, dict[str, Any]] = OrderedDict()
_VIDEO_PREVIEW_LOCK = threading.Lock()


def video_first_frame(path: str) -> Image.Image | None:
    """Giai ma khung dau video H.264 de xem truoc (chi can ffmpeg; khong co -> None)."""
    try:
        st = os.stat(path)
    except OSError:
        return None
    with _VIDEO_PREVIEW_LOCK:
        hit = _VIDEO_PREVIEW_CACHE.get(path)
        if hit and hit.get("mtime") == st.st_mtime and hit.get("size") == st.st_size:
            _VIDEO_PREVIEW_CACHE.move_to_end(path)
            return hit.get("image")
    ff = find_ffmpeg()
    if not ff:
        return None
    cmd = [ff, "-loglevel", "error", "-f", "h264", "-i", path,
           "-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"]
    try:
        res = subprocess.run(cmd, capture_output=True, timeout=15)
    except Exception:
        return None
    if res.returncode != 0 or not res.stdout:
        return None
    try:
        with Image.open(io.BytesIO(res.stdout)) as im:
            frame = im.convert("RGBA")
    except Exception:
        return None
    with _VIDEO_PREVIEW_LOCK:
        _VIDEO_PREVIEW_CACHE[path] = {"mtime": st.st_mtime, "size": st.st_size, "image": frame}
        while len(_VIDEO_PREVIEW_CACHE) > 4:
            _VIDEO_PREVIEW_CACHE.popitem(last=False)
    return frame


def _make_background(layout: dict[str, Any], size: tuple[int, int], t: float) -> Image.Image:
    w, h = size
    bg = layout.get("background") or {}
    btype = bg.get("type") or "color"
    if btype == "color":
        return Image.new("RGBA", (w, h), parse_color(bg.get("value"), parse_color("#05070c")))
    if btype in ("image", "gif"):
        path = resolve_path(bg.get("value"))
        if path:
            media = _load_media(path)
            if media and media.get("frames"):
                frames = media["frames"]
                idx = gif_frame_index(media, t) if (btype == "gif" and len(frames) > 1) else 0
                fit = str(bg.get("fit") or "cover")
                ckey = (path, media.get("mtime"), media.get("size"), idx, w, h, fit)
                with _BG_FIT_LOCK:
                    hit = _BG_FIT_CACHE.get(ckey)
                    if hit is not None:
                        _BG_FIT_CACHE.move_to_end(ckey)
                        return hit.copy()
                fitted = _fit_rgba(frames[idx], (w, h), fit)
                base = Image.new("RGBA", (w, h), parse_color("#05070c"))
                base.alpha_composite(fitted)
                with _BG_FIT_LOCK:
                    _BG_FIT_CACHE[ckey] = base
                    while len(_BG_FIT_CACHE) > _BG_FIT_MAX:
                        _BG_FIT_CACHE.popitem(last=False)
                return base.copy()
        return Image.new("RGBA", (w, h), parse_color("#05070c"))
    canvas = Image.new("RGBA", (w, h), parse_color("#05070c"))
    if btype == "video":
        path = resolve_path(bg.get("value") or DEFAULT_VIDEO_NAME)
        fit = str(bg.get("fit") or "cover")
        st = None
        if path:
            try:
                st = os.stat(path)
            except OSError:
                st = None
        ckey = ("video", path, st.st_mtime if st is not None else None,
                st.st_size if st is not None else None, w, h, fit)
        if st is not None:
            with _BG_FIT_LOCK:
                hit = _BG_FIT_CACHE.get(ckey)
                if hit is not None:
                    _BG_FIT_CACHE.move_to_end(ckey)
                    return hit.copy()
        frame = video_first_frame(path) if path else None
        if frame is not None:
            fitted = _fit_rgba(frame, (w, h), fit)
            canvas.alpha_composite(fitted)
            if st is not None:
                with _BG_FIT_LOCK:
                    _BG_FIT_CACHE[ckey] = canvas
                    while len(_BG_FIT_CACHE) > _BG_FIT_MAX:
                        _BG_FIT_CACHE.popitem(last=False)
            return canvas.copy()
        # Khong co ffmpeg/khong doc duoc video: nen toi. Che do stream that se gui lop phu RGBA.
    return canvas


def _composite_clipped(canvas: Image.Image, layer: Image.Image, x: int, y: int) -> None:
    sx = max(0, -x)
    sy = max(0, -y)
    dx = max(0, x)
    dy = max(0, y)
    cw = min(layer.width - sx, canvas.width - dx)
    ch = min(layer.height - sy, canvas.height - dy)
    if cw <= 0 or ch <= 0:
        return
    if sx or sy or cw < layer.width or ch < layer.height:
        layer = layer.crop((sx, sy, sx + cw, sy + ch))
    canvas.alpha_composite(layer, (dx, dy))


def _is_stale_quota(wd: dict[str, Any], data: dict[str, Any]) -> bool:
    """Widget dang hien quota ma quota-tray da ngung ghi qua lau (xem quota.STALE_AFTER)."""
    return bool(data.get("quota_stale")) and str((wd.get("props") or {}).get("source") or "").startswith("quota_")


def _mark_stale(wd: dict[str, Any], labels: dict[str, str] | None) -> dict[str, Any]:
    """Ban sao widget voi so mau xam (bo nguong canh bao) va nhan vang kem chu "cũ"."""
    props = dict(wd.get("props") or {})
    label = _widget_label(props, str(props.get("source") or ""), labels)
    props.update(label=f"{label} · cũ", label_color="#ffb826", color="#6b7486", warn=0, hot=0)
    return {**wd, "props": props}


def _draw_widget(
    canvas: Image.Image,
    wd: dict[str, Any],
    data: dict[str, Any],
    history: Any,
    t: float,
    overlay: bool,
    labels: dict[str, str] | None = None,
) -> None:
    if _is_stale_quota(wd, data):
        wd = _mark_stale(wd, labels)
    wtype = str(wd.get("type") or "")
    x, y = int(wd.get("x", 0)), int(wd.get("y", 0))
    W, H = max(1, int(wd.get("w", 1))), max(1, int(wd.get("h", 1)))
    props = wd.get("props") or {}
    if wtype == "gauge":
        im = _draw_gauge(wd, data, labels)
        _composite_clipped(canvas, im, x, y)
        return
    if wtype == "rect":
        # Kinh mo: lam mo phan nen phia sau (chi khi khong phai lop phu trong suot).
        try:
            blur = float(props.get("blur") or 0)
        except (TypeError, ValueError):
            blur = 0.0
        if blur > 0 and not overlay:
            x0, y0 = max(0, x), max(0, y)
            x1, y1 = min(canvas.width, x + W), min(canvas.height, y + H)
            if x1 > x0 and y1 > y0:
                crop = canvas.crop((x0, y0, x1, y1)).filter(ImageFilter.GaussianBlur(radius=blur))
                mask = Image.new("L", (x1 - x0, y1 - y0), 0)
                rad = max(0, int(props.get("radius") or 0))
                ImageDraw.Draw(mask).rounded_rectangle(
                    (0, 0, x1 - x0 - 1, y1 - y0 - 1), radius=min(rad, (x1 - x0) // 2, (y1 - y0) // 2), fill=255
                )
                crop.putalpha(mask)
                canvas.alpha_composite(crop, (x0, y0))
        rect_img, pad = _get_rect_layer(W, H, props)
        _composite_clipped(canvas, rect_img, x - pad, y - pad)
        return
    if wtype == "value":
        try:
            vglow = max(0.0, float(props.get("glow") or 0.0))
        except (TypeError, ValueError):
            vglow = 0.0
        vpad = int(math.ceil(vglow * 2.0)) if vglow > 0.0 else 0
        layer = Image.new("RGBA", (W + 2 * vpad, H + 2 * vpad), (0, 0, 0, 0))
        _draw_value(layer, wd, data, labels, pad=vpad)
        _composite_clipped(canvas, layer, x - vpad, y - vpad)
        return
    if wtype == "bar":
        layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        _draw_bar(layer, wd, data, labels)
        _composite_clipped(canvas, layer, x, y)
        return
    if wtype == "graph":
        layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        _draw_graph(layer, wd, data, history, labels)
        _composite_clipped(canvas, layer, x, y)
        return
    if wtype == "clock":
        layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        _draw_clock(layer, wd, t)
        _composite_clipped(canvas, layer, x, y)
        return
    if wtype == "image":
        layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        _draw_image_widget(layer, wd, t)
        _composite_clipped(canvas, layer, x, y)
        return
    # text (co glow / letter_spacing)
    props2 = wd.get("props") or {}
    try:
        tglow = max(0.0, float(props2.get("glow") or 0.0))
    except (TypeError, ValueError):
        tglow = 0.0
    try:
        tls = float(props2.get("letter_spacing") or 0.0)
    except (TypeError, ValueError):
        tls = 0.0
    tpad = int(math.ceil(tglow * 2.0)) if tglow > 0.0 else 0
    layer = Image.new("RGBA", (W + 2 * tpad, H + 2 * tpad), (0, 0, 0, 0))
    tcol = _color_rgba(props2.get("color"), "#f4f7fc")
    gc_raw = str(props2.get("glow_color") or "").strip()
    gcol = _color_rgba(gc_raw, "#f4f7fc") if gc_raw else None
    _draw_text_styled(
        layer,
        (tpad, tpad, W, H),
        str(props2.get("text") or ""),
        font_name=str(props2.get("font") or DEFAULT_FONT),
        size=int(props2.get("size") or 32),
        color=tcol,
        align=str(props2.get("align") or "left"),
        valign=str(props2.get("valign") or "middle"),
        letter_spacing=tls,
        glow=tglow,
        glow_color=gcol,
        prism=_is_prism_str(props2.get("color")),
    )
    _composite_clipped(canvas, layer, x - tpad, y - tpad)


# ---------------------------------------------------------------- render ----
def _history_values(history: Any, key: str) -> list[Any]:
    if history is None:
        return []
    try:
        if isinstance(history, History):
            return history.values(key)
        if isinstance(history, dict):
            v = history.get(key)
            if isinstance(v, dict):
                v = v.get("values")
            return list(v) if isinstance(v, (list, tuple, deque)) else []
        if hasattr(history, "values"):
            v = history.values(key)
            if isinstance(v, (list, tuple, deque)):
                return list(v)
    except Exception:
        return []
    return []


def _size_or_default(size: Any, orient: str) -> tuple[int, int]:
    try:
        if size is not None:
            w, h = int(size[0]), int(size[1])
            if w > 0 and h > 0:
                return (w, h)
    except Exception:
        pass
    return CANVAS_SIZES.get(orient, CANVAS_SIZES["landscape"])


def render(
    layout: dict[str, Any],
    data: dict[str, Any],
    history: Any,
    size: Any,
    overlay: bool = False,
    t: float | None = None,
    labels: dict[str, str] | None = None,
) -> Image.Image:
    """Ve bo cuc thanh anh PIL.

    overlay=True: nen trong suot (RGBA) de phu len video H.264 dang phat.
    overlay=False: anh day du (RGB) voi nen mau/anh/GIF.
    `t` (giay) dung cho dong ho/GIF; bo trong lay time.time().
    """
    if t is None:
        t = time.time()
    t = float(t)
    norm = normalize_layout("render", layout)
    w, h = _size_or_default(size, norm.get("orient", "landscape"))
    if overlay:
        canvas = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    else:
        canvas = _make_background(norm, (w, h), t).convert("RGBA")
    data = data if isinstance(data, dict) else {}
    widgets = list(norm.get("widgets") or [])
    order = sorted(enumerate(widgets), key=lambda pair: (int(pair[1].get("z", 0)), pair[0]))
    for _, wd in order:
        try:
            _draw_widget(canvas, wd, data, history, t, overlay, labels=labels)
        except Exception:
            # Mot widget loi khong duoc lam hong ca khung
            continue
    if overlay:
        return canvas
    return canvas.convert("RGB")


# ---------------------------------------------------------------- key render ----
def layout_sources(layout: dict[str, Any]) -> list[str]:
    out = []
    for wd in layout.get("widgets") or []:
        wtype = wd.get("type")
        props = wd.get("props") or {}
        if wtype in ("value", "gauge", "bar", "graph"):
            src = str(props.get("source") or "")
            if src and src not in out:
                out.append(src)
    return out


def graph_sources(layout: dict[str, Any]) -> list[str]:
    out = []
    for wd in layout.get("widgets") or []:
        if wd.get("type") != "graph":
            continue
        src = str((wd.get("props") or {}).get("source") or "")
        if src and src not in out:
            out.append(src)
    return out


def _round_val(raw: Any) -> Any:
    v = _to_float(raw)
    if v is None:
        return None
    return round(v, 3)


def _media_frame_key(layout: dict[str, Any], t: float) -> Any:
    key: list[Any] = []
    bg = layout.get("background") or {}
    if bg.get("type") == "gif":
        path = resolve_path(bg.get("value"))
        if path:
            media = _load_media(path)
            if media:
                key.append(("bg_gif", path, gif_frame_index(media, t)))
    for wd in layout.get("widgets") or []:
        if wd.get("id") is not None and wd.get("type") == "image":
            props = wd.get("props") or {}
            path = resolve_path(props.get("path") or props.get("file") or props.get("value"))
            if path:
                media = _load_media(path)
                if media and len(media.get("frames") or []) > 1:
                    key.append(("img_gif", wd.get("id"), path, gif_frame_index(media, t)))
        elif wd.get("id") is not None and wd.get("type") == "clock":
            key.append(("clock", wd.get("id"), _clock_text(wd, t)))
    return tuple(key)


def _graph_span(layout: dict[str, Any]) -> int:
    span = 60
    for wd in layout.get("widgets") or []:
        if wd.get("type") != "graph":
            continue
        try:
            span = max(span, int((wd.get("props") or {}).get("seconds") or 60))
        except (TypeError, ValueError):
            pass
    return max(2, min(HISTORY_SECONDS, span))


def render_key(layout: dict[str, Any], data: dict[str, Any], history: Any, t: float) -> tuple:
    """Khoa so sanh: khi du lieu/khung khong doi thi khong can ve lai."""
    data = data if isinstance(data, dict) else {}
    vals = tuple((src, _round_val(data.get(src))) for src in layout_sources(layout))
    span = _graph_span(layout)
    graphs = []
    for src in graph_sources(layout):
        vals_hist = _history_values(history, src)
        graphs.append((src, tuple(_round_val(v) for v in vals_hist[-span:])))
    # so quota dung yen khi quota-tray tat, nen co "cu" phai nam trong khoa thi man moi ve lai
    stale = any(_is_stale_quota(wd, data) for wd in layout.get("widgets") or [])
    return (layout.get("name"), layout.get("orient"), vals, tuple(graphs), _media_frame_key(layout, t), stale)


# ---------------------------------------------------------------- video/ffmpeg ----
def find_ffmpeg() -> str | None:
    try:
        return shutil.which("ffmpeg")
    except Exception:
        return None


def video_convert_available() -> bool:
    return bool(find_ffmpeg())


def turzx_data_dir() -> str:
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, "RogLcdStudio", "turzx")


def ensure_h264(path: Any, log=None) -> str | None:
    """Chuyen .mp4 -> .h264 1280x720 baseline 25 fps trong thu muc du lieu Astryx.

    Tra duong dan .h264; None neu khong co ffmpeg / chuyen loi. File .h264 tra nguyen.
    """
    src = resolve_path(path)
    if not src:
        return None
    low = src.lower()
    if low.endswith(".h264"):
        return src
    ff = find_ffmpeg()
    if not ff:
        if log:
            log("TURZX: không tìm thấy ffmpeg trong PATH để chuyển video .mp4.")
        return None
    out_dir = os.path.join(turzx_data_dir(), "videos")
    try:
        os.makedirs(out_dir, exist_ok=True)
    except OSError:
        return None
    stem = re.sub(r"[^A-Za-z0-9_.-]+", "_", os.path.splitext(os.path.basename(src))[0])[:40] or "video"
    h = hashlib.sha1(os.path.abspath(src).encode("utf-8")).hexdigest()[:10]
    out = os.path.join(out_dir, f"{stem}_{h}.h264")
    try:
        if os.path.isfile(out) and os.path.getsize(out) > 0 and os.path.getmtime(out) >= os.path.getmtime(src):
            return out
    except OSError:
        pass
    cmd = [
        ff,
        "-y",
        "-loglevel",
        "error",
        "-i",
        src,
        "-an",
        "-c:v",
        "libx264",
        "-profile:v",
        "baseline",
        "-level",
        "3.1",
        "-pix_fmt",
        "yuv420p",
        "-vf",
        "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2:black,fps=25",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-f",
        "h264",
        out,
    ]
    try:
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    except Exception as exc:
        if log:
            log(f"TURZX: chuyển video lỗi ({exc}).")
        return None
    if res.returncode != 0 or not os.path.isfile(out) or os.path.getsize(out) <= 0:
        if log:
            msg = (res.stderr or res.stdout or "").strip().splitlines()[-1:]
            log("TURZX: ffmpeg chuyển video lỗi" + (f": {msg[0]}" if msg else "."))
        try:
            if os.path.isfile(out):
                os.remove(out)
        except OSError:
            pass
        return None
    return out


def layout_video_path(layout: dict[str, Any], log=None) -> str | None:
    """Duong dan video H.264 de phat stream cho bo cuc (None neu khong phai video)."""
    bg = (layout or {}).get("background") or {}
    if str(bg.get("type") or "") != "video":
        return None
    src = resolve_path(bg.get("value") or DEFAULT_VIDEO_NAME)
    if not src:
        return None
    low = src.lower()
    if low.endswith(".h264"):
        return src
    if low.endswith(".mp4"):
        return ensure_h264(src, log=log)
    return None


# ---------------------------------------------------------------- transport ----
def transport_image(img: Image.Image, rotate: int = 0) -> Image.Image:
    """Doi anh canvas (1280x720 hoac 720x1280) thanh anh 1280x720 de gui show_landscape().

    Driver xoay 270 do (90 do theo chieu kim dong ho) sang panel doc 720x1280.
    - Anh ngang: gui thang -> panel hien thi dung chieu ngang.
    - Anh doc: xoay 90 do nguoc chieu kim dong ho de panel nhan dung anh doc.
    """
    try:
        r = int(rotate) % 360
    except (TypeError, ValueError):
        r = 0
    r = (r // 90) * 90
    if r == 90:
        img = img.transpose(Image.Transpose.ROTATE_270)  # xoay 90 do CW
    elif r == 180:
        img = img.transpose(Image.Transpose.ROTATE_180)
    elif r == 270:
        img = img.transpose(Image.Transpose.ROTATE_90)
    if img.size == (1280, 720):
        return img
    if img.size == (720, 1280):
        return img.transpose(Image.Transpose.ROTATE_90)  # 90 do CCW -> 1280x720
    # Kich thuoc la: dua ve 1280x720 (uoc tinh huong dong)
    if img.width < img.height:
        img = img.transpose(Image.Transpose.ROTATE_90)
    return ImageOps.fit(img, (1280, 720), Image.Resampling.LANCZOS)


# ---------------------------------------------------------------- runner ----
class TurzxRunner:
    """Luong nen day man TURZX theo applied['turzx']."""

    def __init__(self, ctrl, log=None, device_factory=None, sleep=None):
        self.ctrl = ctrl
        self.log = log or getattr(ctrl, "_log", print)
        self._device_factory = device_factory
        self._sleep = sleep or time.sleep
        self._stop = threading.Event()
        self._wake = threading.Event()
        self._thread: threading.Thread | None = None
        self._screen = None
        self._lock = threading.Lock()
        self._history = History()
        self._feed = None
        self._firmware = ""
        self._mode = ""
        self._active = ""
        self._connected = False
        self._state = "idle"
        self._error = ""
        self._sig = None
        self._setup_done = False
        self._next_try = 0.0
        self._video_bytes = b""
        self._video_path = ""
        self._chunk_size = 0
        self._offset = 0
        self._overlay_at = 0.0
        self._data = None
        self._labels: dict[str, str] = {}
        self._data_at = float("-inf")
        self._last_overlay = None
        self._last_overlay_key = None
        self._last_frame = None
        self._last_frame_key = None
        self._last_tx = None
        self._log_state = "start"
        self._log_token = ""
        self._snap_src = None
        self._snap_cfg = None

    # -- vong doi ---------------------------------------------------------
    @property
    def running(self) -> bool:
        return self._thread is not None and self._thread.is_alive()

    @property
    def connected(self) -> bool:
        return bool(self._connected) and self._screen is not None

    @property
    def history(self) -> History:
        return self._history

    def start(self) -> None:
        if self.running:
            self.restart()
            return
        self._stop.clear()
        self._wake.clear()
        self._thread = threading.Thread(target=self._run, daemon=True, name="TurzxRunner")
        self._thread.start()

    def restart(self) -> None:
        """Danh dau cau hinh/mau da doi -> setup lai sach (dong stream roi mo lai)."""
        self._wake.set()

    def stop(self) -> None:
        self._stop.set()
        self._wake.set()
        if self._thread is not None and self._thread.is_alive() and self._thread is not threading.current_thread():
            self._thread.join(timeout=4.0)
        self._thread = None
        self._close_screen()

    def _close_screen(self) -> None:
        scr, self._screen = self._screen, None
        if scr is not None:
            try:
                scr.close()
            except Exception:
                pass
        self._connected = False
        self._setup_done = False
        self._video_bytes = b""
        self._last_overlay = None
        self._last_overlay_key = None
        self._last_frame = None
        self._last_frame_key = None
        self._last_tx = None

    def _log_state_change(self, state: str, message: str, level: int = 1) -> None:
        if state == self._log_state:
            return
        self._log_state = state
        self.log(message)

    def _log_token_change(self, token: str, message: str) -> None:
        if token == self._log_token:
            return
        self._log_token = token
        self.log(message)

    # -- cfg/data ---------------------------------------------------------
    def _snapshot_cfg(self) -> dict[str, Any]:
        applied = getattr(self.ctrl, "applied", None) or {}
        t = applied.get("turzx")
        if isinstance(t, dict):
            # applied["turzx"] duoc thay bang deepcopy moi moi lan ap dung; giu tham chieu
            # de so bang `is`, khong dung id() (id co the bi tai su dung).
            if t is self._snap_src and self._snap_cfg is not None:
                return self._snap_cfg
            wrapper = {"turzx": copy.deepcopy(t)}
            out = fill_cfg(wrapper)
            self._snap_src = t
            self._snap_cfg = out
            return out
        # Nhanh lui ve cfg la ban nhap bi sua tai cho: khong nho, giu cach cu.
        t = (getattr(self.ctrl, "cfg", None) or {}).get("turzx") or {}
        wrapper = {"turzx": copy.deepcopy(t) if isinstance(t, dict) else {}}
        return fill_cfg(wrapper)

    def _feed_obj(self) -> DataFeed:
        if self._feed is None:
            feed = getattr(self.ctrl, "_turzx_feed", None)
            if feed is None:
                feed = DataFeed(self.ctrl)
                try:
                    self.ctrl._turzx_feed = feed
                except Exception:
                    pass
            self._feed = feed
        return self._feed

    def _data_now(self, now: float, layout: dict[str, Any]) -> dict[str, Any]:
        if self._data is None or (now - self._data_at) >= 1.0:
            try:
                data, reg = self._feed_obj().build(now)
                self._labels = {k: str(m.get("label") or "") for k, m in reg.items() if isinstance(m, dict)}
            except Exception as exc:
                self._log_token_change("dataerr", f"TURZX: lỗi đọc nguồn dữ liệu ({exc})")
                data = self._data or {}
            self._data = data
            self._data_at = now
            # lich su chi luu nguon dang duoc graph dung
            try:
                self._history.extend(data, graph_sources(layout))
            except Exception:
                pass
        return self._data if isinstance(self._data, dict) else {}

    def _device_factory_obj(self):
        if self._device_factory is not None:
            return self._device_factory
        from turzx import device  # noqa: PLC0415 — import muon: pyusb/Crypto chi can tren Windows

        return device.Screen

    # -- mo man -----------------------------------------------------------
    def _open_screen(self, cfg: dict[str, Any], now: float):
        factory = self._device_factory_obj()
        screen = None
        try:
            screen = factory() if callable(factory) and not isinstance(factory, type) else factory()
            firmware = screen.open()
        except Exception as exc:
            name = type(exc).__name__
            if name == "DeviceBusy":
                msg = f'Màn đang bị chương trình khác giữ ({exc}); thử lại sau {RETRY_SECONDS:g}s.'
                self._state = "busy"
                self._error = msg
                self._log_state_change("busy", msg)
            elif name == "DeviceNotFound":
                msg = f'Không thấy màn TURZX 5.2" (1CBE:0050) ({exc}); thử lại sau {RETRY_SECONDS:g}s.'
                self._state = "missing"
                self._error = msg
                self._log_state_change("missing", msg)
            elif name == "DeviceLost":
                msg = f"Mất kết nối màn TURZX ({exc}); thử lại sau {RETRY_SECONDS:g}s."
                self._state = "lost"
                self._error = msg
                self._log_state_change("lost", msg)
            else:
                msg = f"Lỗi mở màn TURZX: {exc}"
                self._state = "error"
                self._error = msg
                self._log_state_change("error", msg)
            if screen is not None:
                try:
                    screen.close()
                except Exception:
                    pass
            self._connected = False
            self._next_try = now + RETRY_SECONDS
            return None
        self._screen = screen
        self._connected = True
        self._firmware = str(firmware or "")
        self._error = ""
        self._state = "ok"
        self._log_state_change("ok", f"TURZX: đã mở màn (firmware {self._firmware or '?'}).")
        return screen

    def _lose(self, exc: BaseException, now: float) -> None:
        msg = f"Mất kết nối màn TURZX ({exc}); thử lại sau {RETRY_SECONDS:g}s."
        self._state = "lost"
        self._error = msg
        self._log_state_change("lost", msg)
        self._close_screen()
        self._next_try = now + RETRY_SECONDS

    # -- setup che do -----------------------------------------------------
    def _setup_screen(self, cfg: dict[str, Any], layout: dict[str, Any], now: float) -> bool:
        screen = self._screen
        if screen is None:
            return False
        brightness = int(cfg.get("brightness", 80))
        use_stream = False
        video_path = ""
        if layout.get("orient") == "landscape" and str((layout.get("background") or {}).get("type") or "") == "video":
            video_path = layout_video_path(layout, log=self.log) or ""
            if video_path:
                try:
                    with open(video_path, "rb") as fh:
                        data = fh.read()
                    if data:
                        self._video_bytes = data
                        use_stream = True
                except OSError as exc:
                    self._log_token_change("videoerr", f"TURZX: không đọc được video {video_path} ({exc}); dùng chế độ frames.")
        if use_stream:
            size = screen.start_stream(fps=STREAM_VIDEO_FPS, brightness=brightness)
            self._chunk_size = int(size)
            self._offset = 0
            self._video_path = video_path
            self._overlay_at = now
            self._last_overlay = None
            self._last_overlay_key = None
            self._mode = "stream"
            self._log_token_change("stream:" + video_path, f"TURZX: stream video ({os.path.basename(video_path)}, chunk {self._chunk_size} byte).")
        else:
            self._mode = "frames"
            self._video_bytes = b""
            self._video_path = ""
            self._last_frame = None
            self._last_frame_key = None
            self._last_tx = None
            screen.clear_overlay()  # lop PNG cua che do stream con giu tren firmware
            screen.brightness(brightness)
            self._log_token_change("frames", "TURZX: chế độ frames.")
        self._setup_done = True
        return True

    def _next_chunk(self) -> tuple[bytes, bool]:
        total = len(self._video_bytes)
        if not total:
            return b"", True
        size = max(1, int(self._chunk_size or 202752))
        start = self._offset if 0 <= self._offset < total else 0
        end = min(start + size, total)
        last = end >= total
        chunk = self._video_bytes[start:end]
        self._offset = 0 if last else end
        return chunk, last

    # -- ticks ------------------------------------------------------------
    def _send_overlay(self, screen, layout, cfg, data, now: float, force_render: bool = False) -> None:
        wall = time.time()  # dong ho can gio that; `now` la monotonic
        key = render_key(layout, data, self._history, wall)
        if force_render or self._last_overlay is None or key != self._last_overlay_key:
            size = CANVAS_SIZES.get(layout.get("orient"), CANVAS_SIZES["landscape"])
            img = render(layout, data, self._history, size, overlay=True, t=wall, labels=self._labels)
            send_img = transport_image(img, int(cfg.get("rotate", 0)))
            self._last_overlay = send_img
            self._last_overlay_key = key
        # Luôn gửi lớp phủ mỗi ~1 giây (firmware giữ lớp phủ cũ nếu không gửi lại);
        # nếu dữ liệu/khung không đổi thì dùng lại ảnh đã render, không vẽ lại.
        screen.show_landscape(self._last_overlay, fmt="png")

    def _stream_tick(self, screen, layout, cfg, now: float) -> None:
        if now >= self._overlay_at or self._last_overlay is None:
            data = self._data_now(now, layout)
            self._send_overlay(screen, layout, cfg, data, now)
            self._overlay_at = now + OVERLAY_SECONDS
        chunk, last = self._next_chunk()
        depth = screen.feed(chunk, last)
        while depth > FLOW_HIGH_WATER and not self._stop.is_set():
            now = time.monotonic()
            if now >= self._overlay_at:
                data = self._data_now(now, layout)
                self._send_overlay(screen, layout, cfg, data, now)
                self._overlay_at = now + OVERLAY_SECONDS
            self._stop.wait(FLOW_POLL_SECONDS)
            depth = screen.stream_status()

    def _frames_tick(self, screen, layout, cfg, now: float) -> None:
        data = self._data_now(now, layout)
        wall = time.time()  # dong ho can gio that; `now` la monotonic
        key = render_key(layout, data, self._history, wall)
        if key == self._last_frame_key and self._last_tx is not None:
            return  # du lieu va khung khong doi -> khong ve lai, khong gui
        size = CANVAS_SIZES.get(layout.get("orient"), CANVAS_SIZES["landscape"])
        img = render(layout, data, self._history, size, overlay=False, t=wall, labels=self._labels)
        send_img = transport_image(img, int(cfg.get("rotate", 0)))
        raw = send_img.tobytes()
        self._last_frame_key = key
        if raw == self._last_tx:
            return
        screen.show_landscape(send_img, fmt="jpeg", quality=STREAM_QUALITY)
        self._last_tx = raw
        self._last_frame = raw

    # -- vong lap ---------------------------------------------------------
    def _run(self) -> None:
        while not self._stop.is_set():
            try:
                cfg = self._snapshot_cfg()
                enabled = bool(cfg.get("enabled", True))
                layouts = cfg.get("layouts") or {}
                active = str(cfg.get("active") or "")
                layout = layouts.get(active) if isinstance(layouts, dict) else None
                if layout is None:
                    layout = next(iter(layouts.values()), _blank_layout())
                # Chua co man / khong bat: dong man va cho.
                if not enabled:
                    self._close_screen()
                    self._mode = ""
                    self._active = ""
                    self._sig = None
                    self._log_state_change("disabled", "TURZX: đã tắt.")
                    self._stop.wait(0.5)
                    continue
                sig = hashlib.sha1(
                    json.dumps(
                        {
                            "brightness": cfg.get("brightness"),
                            "rotate": cfg.get("rotate"),
                            "fps": cfg.get("fps"),
                            "active": active,
                            "layout": layout,
                        },
                        sort_keys=True,
                        ensure_ascii=False,
                        default=str,
                    ).encode("utf-8")
                ).hexdigest()
                now = time.monotonic()
                if sig != self._sig:
                    # doi mau/che do -> setup lai sach, dong stream cu (close gui 123)
                    self._sig = sig
                    self._active = active
                    self._close_screen()
                    self._next_try = 0.0
                    self._log_state_change("reload", "TURZX: cấu hình thay đổi, thiết lập lại màn.")
                if self._screen is None:
                    if self._wake.is_set():
                        self._wake.clear()
                        self._next_try = 0.0
                    if now < self._next_try:
                        self._stop.wait(min(0.5, max(0.02, self._next_try - now)))
                        continue
                    screen = self._open_screen(cfg, now)
                    if screen is None:
                        self._stop.wait(min(0.5, max(0.02, self._next_try - time.monotonic())))
                        continue
                    self._setup_done = False
                if not self._setup_done:
                    try:
                        self._setup_screen(cfg, layout, now)
                    except Exception as exc:
                        if type(exc).__name__ in ("DeviceLost", "DeviceBusy", "DeviceNotFound", "DeviceError", "USBError"):
                            self._lose(exc, time.monotonic())
                            continue
                        self._log_token_change("setuperr:" + str(exc), f"TURZX: lỗi thiết lập màn ({exc}); thử lại.")
                        self._next_try = time.monotonic() + RETRY_SECONDS
                        self._close_screen()
                        continue
                if self._mode == "stream":
                    if self._wake.is_set():
                        self._wake.clear()
                    try:
                        self._stream_tick(self._screen, layout, cfg, now)
                    except Exception as exc:
                        # DeviceLost va loi USB -> dong, thu lai 5s
                        if type(exc).__name__ in ("DeviceLost", "DeviceBusy", "DeviceNotFound", "DeviceError", "USBError"):
                            self._lose(exc, time.monotonic())
                        else:
                            self._log_token_change("tickerr:" + str(exc), f"TURZX: lỗi một nhịp stream ({exc}); bỏ qua.")
                            self._stop.wait(0.1)
                else:
                    if self._wake.is_set():
                        self._wake.clear()
                    try:
                        self._frames_tick(self._screen, layout, cfg, now)
                    except Exception as exc:
                        if type(exc).__name__ in ("DeviceLost", "DeviceBusy", "DeviceNotFound", "DeviceError", "USBError"):
                            self._lose(exc, time.monotonic())
                        else:
                            self._log_token_change("tickerr:" + str(exc), f"TURZX: lỗi một nhịp vẽ ({exc}); bỏ qua.")
                            self._stop.wait(0.2)
                    fps = max(1, min(FPS_MAX, int(cfg.get("fps", 2))))
                    period = 1.0 / float(fps)
                    spent = time.monotonic() - now
                    self._stop.wait(max(0.01, period - spent))
            except Exception as exc:  # noqa: BLE001 — mot vong loi khong duoc giet thread
                self._log_token_change("loop:" + str(exc), f"TURZX: lỗi vòng lặp ({exc}); thử lại.")
                self._stop.wait(0.5)
        self._close_screen()

    # -- thong tin --------------------------------------------------------
    def info(self) -> dict[str, Any]:
        return {
            "connected": self.connected,
            "firmware": self._firmware,
            "mode": self._mode,
            "active": self._active,
            "state": self._state,
            "error": self._error,
            "running": self.running,
        }


# ---------------------------------------------------------------- helpers cho API ----
def get_preview_png(ctrl, layout_id: str | None = None) -> dict[str, Any]:
    """Render ban nhap (cfg['turzx']) thanh PNG data URL."""
    try:
        cfg = (getattr(ctrl, "cfg", None) or {}).get("turzx") or {}
        if not isinstance(cfg, dict):
            cfg = {}
        wrapper = {"turzx": copy.deepcopy(cfg)}
        filled = fill_cfg(wrapper)
        layouts = filled["layouts"]
        lid = str(layout_id or filled.get("active") or "")
        layout = layouts.get(lid)
        if layout is None:
            return {"ok": False, "error": "Không tìm thấy bố cục.", "png": "", "w": 0, "h": 0}
        feed = getattr(ctrl, "_turzx_feed", None) or DataFeed(ctrl)
        try:
            ctrl._turzx_feed = feed
        except Exception:
            pass
        data, reg = feed.build()
        labels = {k: str(m.get("label") or "") for k, m in reg.items() if isinstance(m, dict)}
        hist = None
        runner = getattr(ctrl, "turzx_runner", None)
        if runner is not None:
            hist = runner.history
        size = CANVAS_SIZES.get(layout.get("orient"), CANVAS_SIZES["landscape"])
        img = render(layout, data, hist, size, overlay=False, t=time.time(), labels=labels)
        buf = io.BytesIO()
        img.save(buf, "PNG", compress_level=3)
        b64 = base64.b64encode(buf.getvalue()).decode("ascii")
        return {
            "ok": True,
            "png": "data:image/png;base64," + b64,
            "w": int(img.width),
            "h": int(img.height),
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc), "png": "", "w": 0, "h": 0}


def render_template_thumb(ctrl, template: dict[str, Any]) -> str:
    """Anh PNG data URL cho mot mau co san."""
    feed = getattr(ctrl, "_turzx_feed", None) or DataFeed(ctrl)
    try:
        ctrl._turzx_feed = feed
    except Exception:
        pass
    data, reg = feed.build()
    labels = {k: str(m.get("label") or "") for k, m in reg.items() if isinstance(m, dict)}
    hist = None
    runner = getattr(ctrl, "turzx_runner", None)
    if runner is not None:
        hist = runner.history
    layout = template.get("layout") or template
    size = CANVAS_SIZES.get(layout.get("orient"), CANVAS_SIZES["landscape"])
    img = render(layout, data, hist, size, overlay=False, t=time.time(), labels=labels)
    buf = io.BytesIO()
    img.save(buf, "PNG", compress_level=3)
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode("ascii")


def save_render_samples(out_dir: str, data: dict[str, Any] | None = None) -> list[str]:
    """Ghi anh render cac mau ra `.delegate/turzx-render-*.png` (dung cho test/bao cao)."""
    sample_data: dict[str, Any]
    if data is not None:
        sample_data = dict(data)
    else:
        sample_data = {
            "cpu_temp": 55.4,
            "cpu_load": 27.4,
            "cpu_power": 68.8,
            "cpu_clock": 4200,
            "cpu_clock_max": 5250,
            "gpu_temp": 44.2,
            "gpu_load": 62.5,
            "gpu_power": 188.4,
            "gpu_clock": 2610,
            "gpu_mem_clock": 14001,
            "gpu_vram": 48.0,
            "gpu_fan": 0,
            "ram_temp": 36.0,
            "ram_temp_1": 36.0,
            "ram_temp_2": 35.5,
            "ram_load": 65.2,
            "ram_used_gb": 20.3,
            "ram_total_gb": 32.0,
            "fan_0": 1074,
            "fan_1": 1343,
            "fan_2": 1360,
            "fan_3": 942,
            "fan_4": 1120,
            "fan_5": 1185,
            "fan_6": 1500,
            "fan_0_pwm": 45,
            "fan_1_pwm": 52,
            "fan_2_pwm": 52,
            "fan_3_pwm": 38,
            "fan_4_pwm": 46,
            "fan_5_pwm": 48,
            "fan_6_pwm": 60,
            "pump_rpm": 3629,
            "pump_pwm": 65,
            "water_temp": 37.2,
            "water_flow": 45.0,
            "water_delta": 23.4,
            "leak_pressure": -1.7,
            "d5_temp": 37.2,
            "d5_pump": 4046,
            "d5_pump_pct": 70.0,
            "d5_watt": 14.31,
            "disk_temp": 54.0,
            "disk_0_temp": 40.0,
            "disk_1_temp": 37.0,
            "disk_2_temp": 38.0,
            "disk_3_temp": 54.0,
            "disk_read": 248.5,
            "disk_write": 96.2,
            "net_rx": 42.8,
            "net_tx": 12.4,
            "fps": 144,
            "quota_claude": 54.0,
            "quota_claude_5h": 54.0,
            "quota_claude_tuan": 64.0,
            "quota_chatgpt": 84.0,
            "quota_chatgpt_5h": 84.0,
            "quota_chatgpt_tuan": 46.0,
            "quota_chatgptbiz": 16.0,
            "quota_chatgptbiz_5h": 16.0,
            "quota_chatgptbiz_tuan": 76.0,
            "quota_gemini": 93.7,
            "quota_gemini_5h": 93.7,
            "quota_gemini_tuan": 98.2,
            "quota_opencode": 99.0,
            "quota_opencode_5h": 99.0,
            "quota_opencode_tuan": 99.0,
            "quota_opencode_thang": 100.0,
        }
        fixture_path = os.path.join(BASE_DIR, "tests", "fixtures", "quota_state.json")
        if os.path.isfile(fixture_path):
            try:
                block = quota.load(fixture_path)
                if isinstance(block, dict):
                    for pool in block.get("pools") or []:
                        pid = str(pool.get("id") or "")
                        buckets = pool.get("buckets") or []
                        if pid and buckets:
                            sample_data[f"quota_{pid}"] = _to_float(buckets[0].get("left"))
                            for b in buckets:
                                slug = _slug(b.get("label"))
                                sample_data[f"quota_{pid}_{slug}"] = _to_float(b.get("left"))
            except Exception:
                pass
    hist_keys = (
        "cpu_temp",
        "gpu_temp",
        "cpu_load",
        "gpu_load",
        "fps",
        "ram_load",
        "water_temp",
        "net_rx",
        "net_tx",
        "disk_read",
        "disk_write",
    )
    hist: dict[str, list[float]] = {}
    for k in hist_keys:
        base = float(sample_data.get(k) or 0.0)
        hist[k] = [round(base * (0.78 + 0.36 * (0.5 + 0.5 * math.sin(i * 0.25 + len(k)))), 2) for i in range(60)]
    os.makedirs(out_dir, exist_ok=True)
    paths = []
    for tid, layout in _layout_templates().items():
        size = CANVAS_SIZES.get(layout.get("orient"), CANVAS_SIZES["landscape"])
        img = render(layout, sample_data, hist, size, overlay=False, t=1766000000.0)
        p = os.path.join(out_dir, f"turzx-render-{tid}.png")
        img.save(p, "PNG")
        paths.append(p)
    # them anh overlay cua mau goc
    goc = _layout_templates()["goc"]
    img = render(goc, sample_data, hist, (1280, 720), overlay=True, t=1766000000.0)
    p = os.path.join(out_dir, "turzx-render-goc-overlay.png")
    img.save(p, "PNG")
    paths.append(p)
    return paths
