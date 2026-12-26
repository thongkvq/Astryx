#!/usr/bin/env python3
"""Ghi mau parity cho bo ve man TURZX (turzx_screen).

Cach goi: python3 parity/record_turzx.py --seed N --out parity/turzx.jsonl

- Ep layout_engine BASIC (giong parity/record_text.py) truoc khi import turzx_screen.
- Moi ca ghi mot dong JSON compact: {"fn": "<ten>", "args": [...], "out": ...}.
- Anh render: luu PNG day du khi co chu (exact=false) duoi rust/target/parity-turzx/,
  thumb JPEG base64 luon co de do loi.
- Media (PNG/GIF/h264) sinh tu seed duoi rust/target/parity-turzx/media/.
"""

from __future__ import annotations

import argparse
import base64
import copy
import hashlib
import io
import json
import math
import os
import random
import sys
import time
import unicodedata

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

# Ep BASIC cho moi lan truetype, ke ca cac helper turzx_screen goi.
_ORIG_TRUETYPE = ImageFont.truetype


def _truetype_basic(*args, **kwargs):
    kwargs.setdefault("layout_engine", ImageFont.Layout.BASIC)
    return _ORIG_TRUETYPE(*args, **kwargs)


ImageFont.truetype = _truetype_basic

import turzx_screen as TS  # noqa: E402

TS.get_font.cache_clear()

OUT_DIR = "rust/target/parity-turzx"
MEDIA_DIR = OUT_DIR + "/media"
FONTS = list(TS.FONT_IDS)

FONT_LIST = list(FONTS)
COLOR_CYCLE = [
    "#f4f7fc", "#00e5ff", "prism", "rgb(255,200,10)", "#f0a",
    "#11223344", "", "transparent", "white", "#ff0a2b",
]
TEXT_STRINGS = [
    "Tiếng Việt đủ dấu: Ầ Ễ Ộ Ử ỹ",
    "Nhiệt CPU 62.4°C",
    "Dòng một\nDòng hai có dấu",
    "ROG Astral 5080",
    "Quạt 1200 RPM ↑↓ 99%",
    "Chữ giãn cách đẹp",
    "Một hai ba\nbốn năm sáu\nbảy tám chín",
    "ĂÂĐÊÔƠƯ áàảãạ",
    "",
    "  khoảng trắng  ",
    "Định dạng dài để tự co cỡ chữ trong khung nhỏ hẹp",
    "℃ 42% 1,5 °C",
]

SOURCES = [
    "cpu_temp", "cpu_power", "cpu_load", "cpu_clock", "ram_temp", "ram_load",
    "ram_used_gb", "ram_temp_1", "ram_temp_2", "gpu_temp", "gpu_power", "gpu_load",
    "gpu_vram", "gpu_clock", "disk_0_temp", "disk_1_temp", "disk_2_temp",
    "disk_3_temp", "disk_temp", "disk_read", "disk_write", "water_temp", "pump_rpm",
    "water_flow", "water_delta", "leak_pressure", "pump_pwm", "fan_0", "fan_1",
    "fan_2", "fan_3", "fan_4", "fan_5", "fan_6", "fan_0_pwm", "fan_1_pwm",
    "fan_2_pwm", "fan_3_pwm", "fan_4_pwm", "fan_5_pwm", "fan_6_pwm", "net_rx",
    "net_tx", "fps", "quota_claude_5h", "quota_claude_tuan",
    "quota_chatgpt_5h", "quota_chatgpt_tuan",
    "quota_chatgptbiz_5h", "quota_chatgptbiz_tuan",
    "quota_gemini_5h", "quota_gemini_tuan",
    "quota_opencode_5h", "quota_opencode_tuan", "quota_opencode_thang",
]

BASE_VALUES = {
    "cpu_temp": 62.4, "cpu_power": 118.5, "cpu_load": 47.0, "cpu_clock": 4520.0,
    "ram_temp": 48.0, "ram_load": 63.0, "ram_used_gb": 21.4, "ram_temp_1": 45.5,
    "ram_temp_2": 47.0, "gpu_temp": 71.2, "gpu_power": 285.0, "gpu_load": 88.0,
    "gpu_vram": 74.0, "gpu_clock": 2580.0, "disk_0_temp": 41.0, "disk_1_temp": 39.0,
    "disk_2_temp": 43.0, "disk_3_temp": 45.0, "disk_temp": 44.0, "disk_read": 12.5,
    "disk_write": 3.4, "water_temp": 34.2, "pump_rpm": 3200.0, "water_flow": 4.6,
    "water_delta": 1.8, "leak_pressure": 0.85, "pump_pwm": 55.0,
    "fan_0": 1180.0, "fan_1": 1220.0, "fan_2": 1100.0, "fan_3": 1300.0,
    "fan_4": 1050.0, "fan_5": 1260.0, "fan_6": 1150.0,
    "fan_0_pwm": 40.0, "fan_1_pwm": 45.0, "fan_2_pwm": 50.0, "fan_3_pwm": 55.0,
    "fan_4_pwm": 35.0, "fan_5_pwm": 60.0, "fan_6_pwm": 42.0, "net_rx": 12.5,
    "net_tx": 3.2, "fps": 144.0, "quota_claude_5h": 42.0, "quota_claude_tuan": 65.0,
    "quota_chatgpt_5h": 84.0, "quota_chatgpt_tuan": 46.0,
    "quota_chatgptbiz_5h": 16.0, "quota_chatgptbiz_tuan": 76.0,
    "quota_gemini_5h": 27.0, "quota_gemini_tuan": 58.0, "quota_opencode_5h": 81.0,
    "quota_opencode_tuan": 33.0, "quota_opencode_thang": 70.0,
}

TZ_BY_OFFSET = {0: "UTC", 25200: "XXX-7", -28800: "XXX8"}
CANVASES = [[320, 200], [240, 160], [360, 280], [200, 240], [480, 320], [300, 180], [400, 220]]


# --------------------------------------------------------------- JSON/ghi file --
def clean(v):
    """Doi tuple -> list va chan NaN/Infinity truoc khi json.dumps."""
    if v is None or isinstance(v, (bool, str)):
        return v
    if isinstance(v, int):
        return v
    if isinstance(v, float):
        if not math.isfinite(v):
            raise ValueError("so khong huu han: %r" % (v,))
        return v
    if isinstance(v, (list, tuple)):
        return [clean(x) for x in v]
    if isinstance(v, dict):
        return {str(k): clean(x) for k, x in v.items()}
    raise TypeError("khong ma hoa duoc %r" % (type(v),))


class Rec:
    def __init__(self, fh, seed):
        self.fh = fh
        self.seed = seed
        self.counts = {}
        self.render_idx = 0

    def write(self, fn, args, out):
        obj = {"fn": fn, "args": [clean(a) for a in args], "out": clean(out)}
        line = json.dumps(obj, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        self.fh.write(line + "\n")
        self.fh.flush()
        self.counts[fn] = self.counts.get(fn, 0) + 1


def set_tz(offset):
    os.environ["TZ"] = TZ_BY_OFFSET.get(int(offset), "UTC")
    time.tzset()


def reset_tz():
    os.environ["TZ"] = "UTC"
    time.tzset()


def img_out(im, exact, png_rel=None):
    """out cho anh: w,h,mode,sha256,exact,thumb (JPEG base64), png (khi exact=false)."""
    if im.mode == "RGBA":
        rgb = im.convert("RGB")
    elif im.mode == "RGB":
        rgb = im
    else:
        rgb = im.convert("RGB")
    thumb = rgb
    if thumb.width > 160:
        nw = 160
        nh = max(1, int(round(thumb.height * 160.0 / thumb.width)))
        thumb = thumb.resize((nw, nh), Image.Resampling.LANCZOS)
    buf = io.BytesIO()
    thumb.save(buf, format="JPEG", quality=55)
    out = {
        "w": int(im.width),
        "h": int(im.height),
        "mode": str(im.mode),
        "sha256": hashlib.sha256(im.tobytes()).hexdigest(),
        "exact": bool(exact),
        "thumb": base64.b64encode(buf.getvalue()).decode("ascii"),
    }
    if not exact:
        if not png_rel:
            raise ValueError("exact=false phai co png")
        out["png"] = png_rel
    return out


# ---------------------------------------------------------------------- TZ/history --
def build_history(spec):
    """spec {source: [gia tri...]} -> (TS.History | None, spec doc lai tu History)."""
    if spec is None:
        return None, None
    h = TS.History(600, 1)
    for k in spec:
        for v in spec[k]:
            h.append(k, v)
    rec_spec = {}
    for k in spec:
        vals = []
        for v in h.values(k):
            if isinstance(v, float):
                vals.append(v)
            else:
                vals.append(v)
        rec_spec[str(k)] = vals
    return h, rec_spec


def hist_normal(key, n, rng, base=None):
    b = BASE_VALUES.get(key, 50.0) if base is None else base
    v = float(b)
    vals = []
    for _ in range(int(n)):
        v = v + rng.uniform(-3.0, 3.0)
        v = max(-1e6, min(1e6, v))
        vals.append(round(v, 3))
    return vals


def build_history_for(sources, mode, rng):
    """Tao history cho cac graph source theo mode."""
    if not sources:
        return None
    if mode == "empty":
        return {}
    spec = {}
    for k in sources:
        if mode == "allnull":
            spec[k] = [None] * rng.choice([30, 40, 60])
        elif mode == "short":
            spec[k] = hist_normal(k, rng.choice([2, 5, 9, 12]), rng)
        elif mode == "long":
            spec[k] = hist_normal(k, rng.choice([100, 120]), rng)
        elif mode == "mixed":
            vals = hist_normal(k, rng.choice([30, 45, 60]), rng)
            out = []
            for i, v in enumerate(vals):
                if i % 7 == 3:
                    out.append(None)
                else:
                    out.append(v)
            if rng.random() < 0.5:
                out[0] = None
            spec[k] = out
        elif mode == "extreme":
            vals = hist_normal(k, rng.choice([30, 60]), rng)
            for i in range(0, len(vals), 11):
                vals[i] = round(-vals[i] * 50.0, 3)
            spec[k] = vals
        else:
            spec[k] = hist_normal(k, rng.choice([30, 45, 60, 75, 90]), rng)
    return spec


def layout_has_text(layout, history_obj, labels):
    """Dung quy tac giao thuc de quyet dinh exact (true = khong co chu nao duoc ve)."""
    norm = TS.normalize_layout("render", layout)
    for wd in norm.get("widgets") or []:
        wtype = wd.get("type")
        props = wd.get("props") or {}
        src = str(props.get("source") or "")
        if wtype == "text":
            if str(props.get("text") or "") != "":
                return True
        elif wtype == "value":
            return True
        elif wtype in ("gauge", "bar"):
            if bool(props.get("show_value", True)):
                return True
            if bool(props.get("show_label", True)):
                if TS._widget_label(props, src, labels) != "":
                    return True
        elif wtype == "graph":
            vals = TS._history_values(history_obj, src)
            if not vals:
                return True
            if bool(props.get("show_value", True)):
                return True
            if bool(props.get("show_label", True)):
                if TS._widget_label(props, src, labels) != "":
                    return True
        elif wtype == "clock":
            return True
    return False


def add_render_case(rec, layout, data, history_spec, size, overlay, t, labels, tz):
    hist_obj, rec_hist = build_history(history_spec)
    set_tz(tz)
    try:
        im = TS.render(layout, data, hist_obj, size, overlay=bool(overlay),
                       t=float(t), labels=labels)
    finally:
        reset_tz()
    exact = not layout_has_text(layout, hist_obj, labels)
    idx = rec.render_idx
    rec.render_idx += 1
    png_rel = None
    if not exact:
        png_rel = "%s/seed%d_render_%04d.png" % (OUT_DIR, rec.seed, idx)
        os.makedirs(os.path.dirname(os.path.join(ROOT, png_rel)), exist_ok=True)
        im.save(os.path.join(ROOT, png_rel), "PNG")
    out = img_out(im, exact, png_rel)
    args = [
        layout,
        data,
        rec_hist,
        [int(size[0]), int(size[1])] if size is not None else None,
        bool(overlay),
        float(t),
        labels,
        int(tz),
    ]
    rec.write("turzx.render", args, out)


# ------------------------------------------------------------------- media sinh seed --
def _rand_color(rng):
    return (rng.randint(0, 255), rng.randint(0, 255), rng.randint(0, 255))


def gen_png(path, w, h, rng, alpha=False):
    base = (rng.randint(16, 60), rng.randint(20, 70), rng.randint(30, 90))
    im = Image.new("RGB", (w, h), base)
    d = ImageDraw.Draw(im)
    for _ in range(7):
        x0 = rng.randint(0, w - 1)
        y0 = rng.randint(0, h - 1)
        x1 = min(w, x0 + rng.randint(max(2, w // 5), max(3, w // 2)))
        y1 = min(h, y0 + rng.randint(max(2, h // 4), max(3, h // 2)))
        d.rectangle((x0, y0, x1 - 1, y1 - 1), fill=_rand_color(rng))
    for _ in range(3):
        x0 = rng.randint(0, w - 1)
        y0 = rng.randint(0, h - 1)
        x1 = min(w, x0 + rng.randint(2, max(3, w // 3)))
        y1 = min(h, y0 + rng.randint(2, max(3, h // 3)))
        d.ellipse((x0, y0, x1 - 1, y1 - 1), fill=_rand_color(rng))
    out = im
    if alpha:
        out = im.convert("RGBA")
        am = Image.new("L", (w, h), 255)
        ad = ImageDraw.Draw(am)
        for _ in range(4):
            x0 = rng.randint(0, w - 1)
            y0 = rng.randint(0, h - 1)
            x1 = min(w, x0 + rng.randint(2, max(3, w // 2)))
            y1 = min(h, y0 + rng.randint(2, max(3, h // 2)))
            ad.rectangle((x0, y0, x1 - 1, y1 - 1), fill=rng.choice([96, 128, 160, 200]))
        out.putalpha(am)
    out.save(path, "PNG")


def gen_gif(path, rng):
    w, h = 80, 60
    frames = []
    for _ in range(3):
        im = Image.new("RGB", (w, h), _rand_color(rng))
        d = ImageDraw.Draw(im)
        for _ in range(3):
            x0 = rng.randint(0, w - 1)
            y0 = rng.randint(0, h - 1)
            x1 = min(w, x0 + rng.randint(8, 30))
            y1 = min(h, y0 + rng.randint(8, 24))
            d.rectangle((x0, y0, x1 - 1, y1 - 1), fill=_rand_color(rng))
        frames.append(im.quantize(colors=32, method=Image.Quantize.MEDIANCUT,
                                  dither=Image.Dither.NONE))
    frames[0].save(
        path, format="GIF", save_all=True, append_images=frames[1:],
        duration=[50, 120, 200], loop=0, disposal=2, optimize=False,
    )


def gen_transport(path, w, h, rng):
    im = Image.new("RGBA", (w, h), (20, 24, 34, 255))
    d = ImageDraw.Draw(im)
    nb = 4
    for i in range(nb):
        x0 = i * w // nb
        x1 = (i + 1) * w // nb
        d.rectangle((x0, 0, x1 - 1, h - 1), fill=_rand_color(rng) + (255,))
    for _ in range(3):
        y0 = rng.randint(0, h - 1)
        bh = max(1, h // 12)
        d.rectangle((0, y0, w - 1, min(h - 1, y0 + bh)),
                    fill=_rand_color(rng) + (180,))
    bw = max(4, w // 10)
    bh = max(4, h // 10)
    d.rectangle((0, 0, bw - 1, bh - 1), fill=(255, 0, 0, 255))
    d.rectangle((w - bw, h - bh, w - 1, h - 1), fill=(0, 255, 0, 255))
    d.rectangle((w - bw, 0, w - 1, bh - 1), fill=(0, 0, 255, 255))
    d.rectangle((0, h - bh, bw - 1, h - 1), fill=(255, 255, 0, 255))
    # mot o xam mo de thay huong xoay
    d.rectangle((w // 3, h // 3, max(w // 3 + 2, 2 * w // 3), max(h // 3 + 2, h // 2)),
                fill=(240, 240, 240, 160))
    im.save(path, "PNG")


def gen_media(seed):
    os.makedirs(MEDIA_DIR, exist_ok=True)
    rng = random.Random(seed ^ 0x51A7)
    files = {}
    png_specs = [
        ("bg", 96, 64, False),
        ("bg2", 64, 96, False),
        ("bg3", 40, 30, False),
        ("bg4", 160, 90, False),
        ("bg5", 80, 80, True),
        ("wide", 320, 180, False),
        ("small", 20, 16, False),
    ]
    for name, w, h, alpha in png_specs:
        p = "%s/seed%d_%s.png" % (MEDIA_DIR, seed, name)
        gen_png(os.path.join(ROOT, p), w, h, rng, alpha=alpha)
        files[name] = p
    gif_path = "%s/seed%d_anim.gif" % (MEDIA_DIR, seed)
    gen_gif(os.path.join(ROOT, gif_path), rng)
    files["gif"] = gif_path
    transport = {}
    for w, h in ((1280, 720), (720, 1280), (64, 48), (48, 64)):
        p = "%s/seed%d_transport_%dx%d.png" % (MEDIA_DIR, seed, w, h)
        gen_transport(os.path.join(ROOT, p), w, h, rng)
        transport[(w, h)] = p
    files["transport"] = transport
    junk = "%s/seed%d_junk.h264" % (MEDIA_DIR, seed)
    with open(os.path.join(ROOT, junk), "wb") as f:
        f.write(bytes(rng.randrange(256) for _ in range(48)))
        f.write(b"khong phai video")
    files["junk_h264"] = junk
    return files


# ----------------------------------------------------------------------- layout helpers --
def mk_widget(wid, wtype, x, y, w, h, props, z=0):
    return {
        "id": str(wid), "type": str(wtype),
        "x": int(x), "y": int(y), "w": int(w), "h": int(h), "z": int(z),
        "props": dict(props),
    }


def mk_layout(orient, background, widgets, name="Mẫu"):
    return {
        "name": name,
        "orient": orient,
        "background": background,
        "widgets": widgets,
    }


def place(rng, W, H, ww, hh):
    mode = rng.randrange(5)
    if mode == 0:
        return rng.randint(0, max(0, W - ww)), rng.randint(0, max(0, H - hh))
    if mode == 1:
        return -rng.randint(4, 24), -rng.randint(4, 16)
    if mode == 2:
        return W - max(1, ww // 2), H - max(1, hh // 2)
    if mode == 3:
        return W + rng.randint(2, 12), rng.randint(0, max(0, H - hh))
    return rng.randint(-8, max(0, W - ww + 8)), rng.randint(-8, max(0, H - hh + 8))


def widget_bg(rng, i, files):
    m = i % 6
    if m == 0:
        return {"type": "color", "value": rng.choice(["#05070c", "#101725", "#1b2436", "#2a1a1a"]), "fit": "cover"}
    if m == 1:
        return {"type": "color", "value": "#00000000", "fit": "cover"}
    if m == 2:
        return {"type": "image", "value": files["bg"], "fit": rng.choice(["cover", "contain", "stretch"])}
    return {"type": "color", "value": rng.choice(["#0a0f18", "#0b1020", "#141a26", "#0d1322"]), "fit": "cover"}


def bg_rect_for(rng, i, x, y, ww, hh, W, H):
    if i % 3 != 0:
        return None
    rx = max(0, x - 8)
    ry = max(0, y - 8)
    rw = min(W - rx, ww + 16)
    rh = min(H - ry, hh + 16)
    if rw < 8 or rh < 8:
        return None
    props = {
        "fill": "#111827", "fill2": "", "gradient": "none", "alpha": 150,
        "radius": 12, "chamfer": 0, "chamfer_corners": "all", "skew": 0,
        "outline": "#3e495e", "border_width": 1, "glow": 0, "pattern": "none",
        "pattern_color": "#ffffff", "pattern_alpha": 18, "pattern_spacing": 14,
        "accent_line": "none", "accent_color": "#ff0a2b", "blur": 0,
    }
    return mk_widget("bgrect", "rect", rx, ry, rw, rh, props, z=-1)


# ------------------------------------------------------------------ 1) mau template --
def add_templates(rec, rng, files):
    templates = TS._layout_templates()
    case_i = 0
    for ti, (tid, tpl) in enumerate(templates.items()):
        sources = []
        for wd in tpl.get("widgets") or []:
            src = (wd.get("props") or {}).get("source")
            if src and str(src) not in sources:
                sources.append(str(src))
        gsources = TS.graph_sources(tpl)
        for orient in ("landscape", "portrait"):
            for variant in ("du", "thieu", "cuc_tri"):
                lay = copy.deepcopy(tpl)
                lay["orient"] = orient
                size = [1280, 720] if orient == "landscape" else [720, 1280]
                if variant == "du":
                    data = {k: BASE_VALUES.get(k, 33.3) for k in sources}
                    data["cpu_temp"] = BASE_VALUES["cpu_temp"]
                    data["fps"] = BASE_VALUES["fps"]
                    mode = "normal" if case_i % 3 else "long"
                elif variant == "thieu":
                    data = data_partial(sources, rng)
                    mode = ["empty", "allnull", "short", "normal"][ti % 4]
                else:
                    data = data_extreme(sources, rng)
                    mode = ["mixed", "extreme", "long"][ti % 3]
                hspec = build_history_for(gsources, mode, rng) if gsources else None
                overlay = (case_i % 2 == 0)
                t = round(1766500000.0 + (case_i % 29) * 0.5 + (0.25 if case_i % 3 == 0 else 0.0), 3)
                if case_i % 3 == 0:
                    labels = None
                else:
                    labels = {
                        "cpu_temp": "Nhiệt CPU", "gpu_temp": "Nhiệt GPU", "fps": "FPS",
                        "quota_claude_5h": "Claude 5 giờ", "gpu_power": "Điện năng GPU",
                    }
                tz = 0
                if case_i % 4 == 3:
                    tz = 25200 if (case_i // 4) % 2 == 0 else -28800
                add_render_case(rec, lay, data, hspec, size, overlay, t, labels, tz)
                case_i += 1


def data_partial(keys, rng):
    ks = list(keys)
    n_present = min(len(ks), 3 + rng.randrange(4)) if ks else 0
    present = set(ks[:n_present])
    d = {}
    for i, k in enumerate(ks):
        if k in present:
            d[k] = BASE_VALUES.get(k, 12.5)
        elif i % 5 == 0:
            d[k] = None
    d["khong_dung"] = 99
    return d


def data_extreme(keys, rng):
    d = {}
    for i, k in enumerate(keys):
        m = i % 9
        if m == 0:
            d[k] = 1e12
        elif m == 1:
            d[k] = 0.000123
        elif m == 2:
            d[k] = -9876.5
        elif m == 3:
            d[k] = "42%"
        elif m == 4:
            d[k] = "1,5 °C"
        elif m == 5:
            d[k] = [12.5, "°C"]
        elif m == 6:
            d[k] = {"value": 77.7, "unit": "rpm"}
        elif m == 7:
            d[k] = None
        else:
            d[k] = "-273,15 °C"
    d["quota_stale"] = True
    return d


# ------------------------------------------------------------------ 2) tung loai widget --
WIDGET_COUNT = 26


def add_text_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice(CANVASES)
        ww = max(24, min(W - 10, rng.choice([min(W, 240), min(W, 160), min(W, 300), 200])))
        hh = max(24, min(H - 10, rng.choice([60, 90, 120, max(40, H // 2)])))
        x, y = place(rng, W, H, ww, hh)
        props = {
            "text": unicodedata.normalize("NFC", TEXT_STRINGS[i % len(TEXT_STRINGS)]),
            "size": [12, 16, 20, 24, 32, 40, 48, 56, 72][i % 9] + (4 if i % 7 == 0 else 0),
            "font": FONT_LIST[i % 5],
            "color": COLOR_CYCLE[i % len(COLOR_CYCLE)],
            "align": ["left", "center", "right"][i % 3],
            "valign": ["top", "middle", "bottom"][(i // 3) % 3],
            "glow": [0, 0, 3, 8, 12][i % 5],
            "glow_color": ["", "#ff0a2b", "rgb(0,229,255)", "#f0a", "transparent"][i % 5],
            "letter_spacing": [0, 0.5, -0.75, 1.5, 2.5, -1.25, 0.25, 3.0][i % 8],
        }
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("t1", "text", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu text %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, {}, None, size, False,
                        round(1766500000.0 + i * 0.25, 3), None, 0)


def add_value_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice(CANVASES)
        ww = max(60, min(W - 10, rng.choice([min(W, 260), min(W, 220), min(W, 300)])))
        hh = max(40, min(H - 10, rng.choice([max(60, H // 3), max(80, H // 2), 120])))
        x, y = place(rng, W, H, ww, hh)
        src = SOURCES[i % len(SOURCES)]
        raw = [72.5, 45, 0, -12.5, 100, 1234.5, 3.5, 62.4][i % 8]
        if i % 9 == 4:
            raw = "42%"
        elif i % 9 == 5:
            raw = [12.5, "°C"]
        elif i % 9 == 6:
            raw = {"value": 77.7, "unit": "rpm"}
        elif i % 9 == 7:
            raw = None
        data = {src: raw}
        props = {
            "source": src,
            "label": "" if i % 5 == 0 else ["Nhiệt CPU", "Điện năng", "Tải GPU", "Dung lượng", "FPS", "Quạt CPU"][i % 6],
            "show_label": (i % 4 != 0),
            "decimals": i % 5,
            "unit": ["", "°C", "%", "W", "RPM", "V"][i % 6],
            "size": [24, 32, 48, 64, 40, 56][i % 6],
            "label_size": [10, 12, 14, 16, 20][i % 5],
            "font": FONT_LIST[i % 5],
            "label_font": FONT_LIST[(i + 2) % 5],
            "color": COLOR_CYCLE[i % len(COLOR_CYCLE)],
            "label_color": ["#8491a6", "#ffb826", "rgb(200,220,255)", "#3fb950"][i % 4],
            "align": ["left", "center", "right"][i % 3],
            "warn": 0, "hot": 0, "warn_color": "#ffb826", "hot_color": "#ff2a5c",
            "invert_threshold": False,
            "prism": (i % 7 == 3),
            "glow": [0, 0, 3, 8][i % 4],
        }
        if i % 4 == 1:
            props.update(warn=50, hot=85)
            data[src] = 88
        elif i % 4 == 2:
            props.update(warn=20, hot=5, invert_threshold=True)
            data[src] = 3
        labels = {src: "Nhãn ghi đè"} if i % 6 == 0 else None
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("v1", "value", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu value %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, data, None, size, False,
                        round(1766500000.0 + i * 0.25, 3), labels, 0)


def add_gauge_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice([[240, 240], [280, 260], [200, 200], [320, 240], [220, 260], [300, 300]])
        ww = min(W - 10, rng.choice([180, 200, 220, 240]))
        hh = min(H - 10, rng.choice([180, 200, 220, 240]))
        x, y = place(rng, W, H, ww, hh)
        src = SOURCES[(i * 3) % len(SOURCES)]
        raw = [72.5, 45, 0, 100, -5, 150, 33.3, None][i % 8]
        data = {src: raw}
        show_label = True
        show_value = True
        if i % 6 == 0:
            show_label = False
        if i % 4 == 0:
            show_value = False
        if i % 12 == 3:
            show_label = False
            show_value = False
        if i % 12 == 4:
            show_label = True
            show_value = False
        gmin, gmax = [(0, 100), (-20, 120), (10, 90), (0, 1), (50, 20), (0, 250)][i % 6]
        start, end = [(135, 405), (210, 510), (90, 450), (0, 360), (-45, 225)][i % 5]
        props = {
            "source": src,
            "label": ["Nhiệt CPU", "Tải GPU", "Mức dùng", "Quạt", "PWM", ""][i % 6],
            "show_label": show_label,
            "show_value": show_value,
            "min": gmin, "max": gmax,
            "thickness": [6, 10, 18, 28, 40][i % 5],
            "style": "segments" if i % 2 else "arc",
            "segments": [8, 16, 24, 36][i % 4],
            "glow": [0, 0, 4, 10][i % 4],
            "prism": (i % 8 == 3),
            "color": COLOR_CYCLE[i % len(COLOR_CYCLE)],
            "track": ["#1c222f", "#2a3345", "rgb(20,26,40)", "#33445566"][i % 4],
            "warn": 0, "hot": 0, "warn_color": "#ffb826", "hot_color": "#ff2a5c",
            "invert_threshold": False,
            "decimals": i % 5,
            "unit": ["", "°C", "%", "W", "RPM", "V"][i % 6],
            "value_size": [0, 0, 0, 16, 24, 32][i % 6],
            "font": FONT_LIST[i % 5],
            "label_font": FONT_LIST[(i + 1) % 5],
            "start_angle": start, "end_angle": end,
        }
        if i % 4 == 1:
            props.update(warn=50, hot=85)
            data[src] = 88.0
        elif i % 4 == 2:
            props.update(warn=20, hot=5, invert_threshold=True)
            data[src] = 3.0
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("g1", "gauge", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu gauge %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, data, None, size, False,
                        round(1766500000.0 + i * 0.25, 3), None, 0)


def add_bar_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        vertical = (i % 3 == 2)
        if vertical:
            W, H = rng.choice([[160, 260], [200, 280], [120, 220], [240, 300], [180, 240]])
            ww = min(W - 10, rng.choice([60, 80, 100]))
            hh = min(H - 10, rng.choice([160, 200, 220]))
        else:
            W, H = rng.choice([[320, 200], [360, 160], [300, 150], [400, 220], [280, 120]])
            ww = min(W - 10, rng.choice([220, 240, 300]))
            hh = min(H - 10, rng.choice([60, 80, 100, 120]))
        x, y = place(rng, W, H, ww, hh)
        src = SOURCES[(i * 5) % len(SOURCES)]
        raw = [0, 47.5, 100, 132, -10, None, "42%", [88, "%"]][i % 8]
        data = {src: raw}
        show_label = True
        show_value = True
        if i % 8 == 4:
            show_label = False
        if i % 8 == 5:
            show_value = False
        if i % 8 == 6:
            show_label = False
            show_value = False
        bmin, bmax = [(0, 100), (0, 16), (-20, 80), (0, 250), (10, 90), (100, 0)][i % 6]
        props = {
            "source": src,
            "label": ["Tải CPU", "Nhiệt GPU", "PWM Quạt", "Dung lượng", ""][i % 5],
            "show_label": show_label,
            "show_value": show_value,
            "min": bmin, "max": bmax,
            "direction": "vertical" if vertical else "horizontal",
            "style": "segments" if i % 2 else "solid",
            "segments": [4, 12, 16, 32][i % 4],
            "skew": [-20, -6, 0, 12, 24][i % 5],
            "prism": (i % 7 == 3),
            "thickness": [0, 0, 8, 16][i % 4],
            "color": COLOR_CYCLE[i % len(COLOR_CYCLE)],
            "track": ["#1c222f", "#2a3345", "rgb(20,26,40)"][i % 3],
            "radius": [0, 3, 8, 16][i % 4],
            "warn": 0, "hot": 0, "warn_color": "#ffb826", "hot_color": "#ff2a5c",
            "invert_threshold": False,
            "decimals": i % 5,
            "unit": ["", "°C", "%", "W", "RPM", "V"][i % 6],
            "label_size": [10, 14, 16, 20][i % 4],
            "value_size": [16, 20, 24][i % 3],
            "font": FONT_LIST[i % 5],
            "label_font": FONT_LIST[(i + 3) % 5],
        }
        if i % 4 == 1:
            props.update(warn=50, hot=85)
            data[src] = 88.0
        elif i % 4 == 2:
            props.update(warn=20, hot=5, invert_threshold=True)
            data[src] = 3.0
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("b1", "bar", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu bar %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, data, None, size, False,
                        round(1766500000.0 + i * 0.25, 3), None, 0)


def add_graph_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice([[440, 260], [400, 240], [360, 240], [480, 300], [320, 200], [420, 220]])
        ww = min(W - 10, rng.choice([300, 340, 380]))
        hh = min(H - 10, rng.choice([120, 150, 170, 200]))
        x, y = place(rng, W, H, ww, hh)
        src = SOURCES[(i * 2) % len(SOURCES)]
        mode = "normal"
        if i % 10 == 0:
            mode = "empty"
        elif i % 10 == 1:
            mode = "allnull"
        elif i % 10 == 2:
            mode = "mixed"
        elif i % 10 == 3:
            mode = "short"
        elif i % 10 == 4:
            mode = "long"
        hspec = build_history_for([src], mode, rng)
        raw = [42.5, 0, 100, 123.4, -3.2, None, 71.0, "55%"][i % 8]
        data = {src: raw}
        show_label = True
        show_value = True
        if i % 9 == 4:
            show_label = False
            show_value = False
        elif i % 9 == 5:
            show_value = False
        elif i % 9 == 6:
            show_label = False
        auto_range = (i % 3 != 0)
        gmin, gmax = [(0, 100), (-50, 50), (10, 80), (0, 250)][i % 4]
        props = {
            "source": src,
            "label": ["Nhiệt CPU", "Nhiệt GPU", "FPS", "Mạng", ""][i % 5],
            "show_label": show_label,
            "show_value": show_value,
            "auto_range": auto_range,
            "min": gmin, "max": gmax,
            "seconds": [10, 20, 30, 60, 120, 300][i % 6],
            "color": ["#00e5ff", "#f4f7fc", "#ff0a2b", "#3fb950", "rgb(255,200,10)", "#7c5cff"][i % 6],
            "fill": (i % 2 == 0),
            "fill_alpha": [0, 30, 60, 120][i % 4],
            "line_width": [1, 2, 3, 5][i % 4],
            "glow": [0, 0, 4, 8][i % 4],
            "grid": (i % 3 != 0),
            "decimals": i % 5,
            "unit": ["", "°C", "%", "W", "RPM", "V"][i % 6],
            "label_size": [10, 14, 18][i % 3],
            "value_size": [14, 18, 22][i % 3],
            "font": FONT_LIST[i % 5],
            "label_font": FONT_LIST[(i + 4) % 5],
        }
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("gr1", "graph", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu graph %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, data, hspec, size, False,
                        round(1766500000.0 + i * 0.25, 3), None, 0)


CLOCK_FORMATS = [
    "%H:%M", "%H:%M:%S", "%d/%m/%Y", "%A, %d/%m/%Y", "%Y-%m-%d %H:%M:%S",
    "%I:%M %p", "%a %b %d", "Lúc %H giờ %M", "%% %j %w %y", "%d-%b-%Y %H:%M",
    "%B %Y", "%a %d/%m %H:%M:%S",
]
CLOCK_TIMES = [
    1766500000, 951782400, 0, 86399, 1767225599, 1766500000.5,
    951782400.25, 1766500000.75, 86400, 1700000000.125,
]


def add_clock_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice([[300, 140], [360, 160], [240, 120], [420, 180], [200, 100], [320, 150]])
        ww = min(W - 10, rng.choice([200, 240, 280, 300]))
        hh = min(H - 10, rng.choice([80, 100, 120]))
        x, y = place(rng, W, H, ww, hh)
        fmt = CLOCK_FORMATS[i % len(CLOCK_FORMATS)]
        t = CLOCK_TIMES[i % len(CLOCK_TIMES)]
        tz = 25200 if i % 4 == 1 else (-28800 if i % 4 == 2 else 0)
        props = {
            "format": fmt,
            "label": ["Giờ", "Ngày", "Bây giờ", ""][i % 4],
            "show_label": (i % 3 == 0),
            "size": [24, 32, 48, 64, 80][i % 5],
            "label_size": [10, 14, 16][i % 3],
            "color": ["#f4f7fc", "#f0a", "rgb(0,229,255)", "white", "#ff0a2b"][i % 5],
            "label_color": ["#8491a6", "#ffb826", "rgb(200,220,255)"][i % 3],
            "font": FONT_LIST[i % 5],
            "label_font": FONT_LIST[(i + 2) % 5],
            "align": ["left", "center", "right"][i % 3],
            "valign": ["top", "middle", "bottom"][(i // 2) % 3],
        }
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("clk1", "clock", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu clock %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, {}, None, size, False, t, None, tz)


def add_image_cases(rec, rng, files):
    paths = [files["bg"], files["bg2"], files["bg3"], files["bg4"], files["bg5"], files["gif"]]
    gif_ts = [0.01, 0.10, 0.25, 0.50, 0.02, 0.15, 0.20]
    for i in range(WIDGET_COUNT):
        W, H = rng.choice([[320, 220], [240, 180], [360, 240], [200, 200], [420, 280], [200, 120]])
        ww = min(W - 10, rng.choice([100, 140, 180, 220]))
        hh = min(H - 10, rng.choice([80, 100, 140, 180]))
        x, y = place(rng, W, H, ww, hh)
        if i % 9 == 8:
            path = None
        elif i % 11 == 2:
            path = ""
        elif i % 13 == 5:
            path = "rust/target/parity-turzx/media/khong_ton_tai.png"
        else:
            path = paths[i % len(paths)]
        props = {
            "path": path,
            "fit": ["contain", "cover", "stretch"][i % 3],
            "opacity": [100, 35, 0, 60, 100][i % 5],
            "radius": [0, 4, 12, 24][i % 4],
        }
        widgets = []
        br = bg_rect_for(rng, i, x, y, ww, hh, W, H)
        if br is not None:
            widgets.append(br)
        widgets.append(mk_widget("img1", "image", x, y, ww, hh, props, z=i % 3))
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu image %d" % i)
        size = None if i % 13 == 5 else [W, H]
        t = gif_ts[i % len(gif_ts)] if path == files["gif"] else round(1766500000.0 + i * 0.25, 3)
        add_render_case(rec, lay, {}, None, size, False, t, None, 0)


def add_rect_cases(rec, rng, files):
    for i in range(WIDGET_COUNT):
        W, H = rng.choice([[320, 200], [240, 160], [360, 280], [200, 240], [480, 320], [120, 80]])
        if i == WIDGET_COUNT - 1:
            W, H = 120, 80
            ww, hh = 40, 24
        else:
            ww = max(16, min(W - 10, rng.choice([140, 200, 260, min(W, 300)])))
            hh = max(16, min(H - 10, rng.choice([60, 100, 140, 200])))
        x, y = place(rng, W, H, ww, hh)
        gradient = ["none", "horizontal", "vertical", "diagonal"][i % 4]
        fill = ["#0b0e15", "prism", "#1b2436", "rgb(30,40,60)", "transparent", "#f0a", ""][i % 7]
        fill2 = ["#141824", "#ff0a2b", "#00e5ff", ""][(i // 4) % 4] if gradient != "none" else ""
        props = {
            "fill": fill,
            "fill2": fill2,
            "gradient": gradient,
            "alpha": [180, 35, 120, 255, 0, 200][i % 6],
            "radius": [16, 0, 4, 40, 24][i % 5],
            "chamfer": [0, 8, 24, 12][i % 4],
            "chamfer_corners": ["all", "tl_br", "tr_bl", "tr", "bl"][(i // 2) % 5],
            "skew": [0, -30, -10, 12, 28][i % 5],
            "outline": ["#3e495e", "#f4f7fc", "rgb(0,229,255)", "prism", ""][i % 5],
            "border_width": [0, 1, 2, 4][i % 4],
            "glow": [0, 0, 3, 10][i % 4],
            "pattern": ["none", "stripes", "hex", "grid", "brushed"][i % 5],
            "pattern_color": ["#ffffff", "#00e5ff", "rgb(255,10,43)", "#ffb826"][i % 4],
            "pattern_alpha": [18, 60, 120, 255, 0][i % 5],
            "pattern_spacing": [4, 14, 30, 64, 7, 128][i % 6],
            "accent_line": ["none", "top", "bottom", "left"][i % 4],
            "accent_color": ["#ff0a2b", "prism", "#00e5ff", ""][i % 4],
            "blur": [0, 0, 2, 6][i % 4],
        }
        widgets = [mk_widget("r1", "rect", x, y, ww, hh, props, z=i % 3)]
        lay = mk_layout("landscape", widget_bg(rng, i, files), widgets, name="Mẫu rect %d" % i)
        size = None if i % 13 == 5 else [W, H]
        add_render_case(rec, lay, {}, None, size, False,
                        round(1766500000.0 + i * 0.25, 3), None, 0)


# ------------------------------------------------------------------ 3) nen & hoa tiet --
def add_background_cases(rec, rng, files):
    cases = []
    # (background, [w,h], t, widgets)
    cases.append(("color", {"type": "color", "value": "#05070c", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "#abc", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "#11223344", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "rgb(30,60,90)", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "rgba(255,0,0,0.5)", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "transparent", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "white", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": None, "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": "notacolor", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("color", {"type": "color", "value": [30, 60, 90, 200], "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("none", None, [320, 200], 1766500000.0))
    cases.append(("garbage", "garbage", [320, 200], 1766500000.0))
    cases.append(("weird", {"type": "weird", "value": "#123456", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg"], "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg2"], "fit": "contain"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg4"], "fit": "stretch"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg4"], "fit": "cover"}, [80, 60], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg3"], "fit": "cover"}, [480, 320], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg5"], "fit": "contain"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["bg"], "fit": "cover"}, [64, 96], 1766500000.0))
    cases.append(("img", {"type": "image", "value": files["small"], "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": "rust/target/parity-turzx/media/nope_bg.png", "fit": "cover"}, [320, 200], 1766500000.0))
    cases.append(("img", {"type": "image", "value": "rust/target/parity-turzx/media/nope_bg.png", "fit": "contain"}, [320, 200], 1766500000.0))
    # GIF: 3 khung, t chon khung khac nhau
    for t, fit, size in [
        (0.01, "cover", [240, 160]), (0.10, "cover", [240, 160]),
        (0.25, "cover", [240, 160]), (0.50, "stretch", [200, 120]),
        (0.15, "contain", [200, 160]), (1766500000.37, "contain", [200, 160]),
    ]:
        cases.append(("gif", {"type": "gif", "value": files["gif"], "fit": fit}, size, t))
    # video (bg_rog.h264) neu co ffmpeg
    have_video = bool(TS.find_ffmpeg()) and os.path.isfile(os.path.join(ROOT, "turzx/assets/bg_rog.h264"))
    if have_video:
        for fit, size in [("cover", [320, 180]), ("stretch", [320, 200]), ("contain", [320, 180])]:
            cases.append(("video", {"type": "video", "value": "turzx/assets/bg_rog.h264", "fit": fit}, size, 1766500000.0))
    cases.append(("video", {"type": "video", "value": "turzx/assets/khong_ton_tai.h264", "fit": "cover"}, [320, 180], 1766500000.0))
    cases.append(("video", {"type": "video", "value": files["junk_h264"], "fit": "cover"}, [320, 180], 1766500000.0))
    cases.append(("emptylist", {"type": "color", "value": "", "fit": "cover"}, [200, 120], 1766500000.0))

    for ci, (tag, bg, size, t) in enumerate(cases):
        lay = {"name": "Nền %s %d" % (tag, ci), "orient": "landscape", "widgets": []}
        if bg is not None:
            lay["background"] = bg
        add_render_case(rec, lay, {}, None, size, False, t, None, 0)


def rect_props(base):
    props = {
        "fill": "#0b0e15", "fill2": "", "gradient": "none", "alpha": 200,
        "radius": 12, "chamfer": 0, "chamfer_corners": "all", "skew": 0,
        "outline": "#3e495e", "border_width": 1, "glow": 0,
        "pattern": "none", "pattern_color": "#ffffff", "pattern_alpha": 18,
        "pattern_spacing": 14, "accent_line": "none", "accent_color": "#ff0a2b",
        "blur": 0,
    }
    props.update(base)
    return props


def add_pattern_cases(rec, rng, files):
    """Cac ca rect hoa tiet / gradient / vien / cache. exact=true het."""
    cases = []

    def one(w, h, props, at=(0, 0), canvas=None, bg="#101826"):
        x, y = at
        W, H = canvas if canvas else (max(120, w), max(80, h))
        lay = mk_layout("landscape", {"type": "color", "value": bg, "fit": "cover"},
                        [mk_widget("r1", "rect", x, y, w, h, rect_props(props), z=1)],
                        name="Hoa tiết")
        cases.append((lay, [W, H], 0))

    # stripes: spacing 4,7,14,30,64,128; alpha 0/18/120/255; size nho/lon
    one(640, 200, {"pattern": "stripes", "pattern_spacing": 4, "pattern_alpha": 255})
    one(300, 150, {"pattern": "stripes", "pattern_spacing": 7, "pattern_alpha": 120})
    one(240, 120, {"pattern": "stripes", "pattern_spacing": 14, "pattern_alpha": 18})
    one(200, 120, {"pattern": "stripes", "pattern_spacing": 30, "pattern_alpha": 60})
    one(320, 160, {"pattern": "stripes", "pattern_spacing": 64, "pattern_alpha": 120})
    one(320, 160, {"pattern": "stripes", "pattern_spacing": 128, "pattern_alpha": 18})
    one(200, 120, {"pattern": "stripes", "pattern_spacing": 14, "pattern_alpha": 0})
    one(120, 80, {"pattern": "stripes", "pattern_spacing": 4, "pattern_alpha": 120, "radius": 0}, canvas=[120, 80])
    one(120, 80, {"pattern": "stripes", "pattern_spacing": 14, "pattern_alpha": 120}, canvas=[120, 80], bg="#00000000")
    # hex
    one(240, 160, {"pattern": "hex", "pattern_spacing": 7, "pattern_alpha": 120})
    one(240, 160, {"pattern": "hex", "pattern_spacing": 14, "pattern_alpha": 18})
    one(200, 120, {"pattern": "hex", "pattern_spacing": 30, "pattern_alpha": 60})
    one(320, 160, {"pattern": "hex", "pattern_spacing": 64, "pattern_alpha": 120})
    one(200, 120, {"pattern": "hex", "pattern_spacing": 128, "pattern_alpha": 255})
    # grid
    one(240, 160, {"pattern": "grid", "pattern_spacing": 4, "pattern_alpha": 120})
    one(240, 160, {"pattern": "grid", "pattern_spacing": 14, "pattern_alpha": 18})
    one(320, 160, {"pattern": "grid", "pattern_spacing": 64, "pattern_alpha": 255})
    one(200, 120, {"pattern": "grid", "pattern_spacing": 128, "pattern_alpha": 60})
    # brushed
    one(240, 160, {"pattern": "brushed", "pattern_spacing": 4, "pattern_alpha": 120})
    one(240, 160, {"pattern": "brushed", "pattern_spacing": 14, "pattern_alpha": 18})
    one(320, 160, {"pattern": "brushed", "pattern_spacing": 64, "pattern_alpha": 120})
    one(200, 120, {"pattern": "brushed", "pattern_spacing": 128, "pattern_alpha": 60})
    # size nho W/H = 40x24
    one(40, 24, {"pattern": "stripes", "pattern_spacing": 4, "pattern_alpha": 120, "radius": 0}, canvas=[120, 80])
    one(40, 24, {"pattern": "hex", "pattern_spacing": 7, "pattern_alpha": 60, "radius": 0}, canvas=[120, 80])
    one(40, 24, {"pattern": "grid", "pattern_spacing": 14, "pattern_alpha": 120, "radius": 0}, canvas=[120, 80])
    one(40, 24, {"pattern": "brushed", "pattern_spacing": 14, "pattern_alpha": 60, "radius": 0}, canvas=[120, 80])
    # gradient + fill2
    one(240, 120, {"fill": "#0b0e15", "fill2": "#ff0a2b", "gradient": "horizontal"})
    one(240, 120, {"fill": "#0b0e15", "fill2": "#00e5ff", "gradient": "vertical", "radius": 12, "chamfer": 16})
    one(240, 120, {"fill": "#0b0e15", "fill2": "#3fb950", "gradient": "diagonal", "skew": -20})
    one(240, 120, {"fill": "prism", "gradient": "none"})
    one(240, 120, {"fill": "prism", "gradient": "diagonal", "alpha": 120})
    # outline prism + glow, accent_line
    one(240, 120, {"outline": "prism", "glow": 6, "border_width": 2, "fill": "#0b0e15"})
    one(240, 120, {"accent_line": "top", "accent_color": "prism"})
    one(240, 120, {"accent_line": "bottom", "accent_color": "#00e5ff", "pattern": "hex", "pattern_spacing": 14, "pattern_alpha": 40})
    one(240, 120, {"accent_line": "left", "accent_color": "prism", "skew": 12})
    # chamfer_corners
    for cc in ("all", "tl_br", "tr_bl", "tr", "bl"):
        one(200, 120, {"chamfer": 24, "chamfer_corners": cc, "skew": 0})
    # skew am/duong
    one(240, 120, {"skew": -30, "fill": "#1b2436"})
    one(240, 120, {"skew": 32, "fill": "#1b2436", "outline": "#00e5ff"})
    # blur > 0 tren nen anh
    for blur in (2, 6):
        lay = mk_layout("landscape", {"type": "image", "value": files["bg4"], "fit": "cover"}, [
            mk_widget("r1", "rect", 60, 40, 200, 120,
                      rect_props({"fill": "#0b0e15", "alpha": 120, "radius": 16, "blur": blur}), z=1),
        ], name="Blur %d" % blur)
        cases.append((lay, [320, 200], 0))
    # nhieu rect: cache cung props khac vi tri, va doi props
    same = rect_props({"fill": "#123", "alpha": 190, "radius": 12, "pattern": "stripes",
                       "pattern_spacing": 14, "pattern_alpha": 60, "outline": "#00e5ff"})
    lay = mk_layout("landscape", {"type": "color", "value": "#05070c", "fit": "cover"}, [
        mk_widget("a", "rect", 20, 20, 120, 80, same, z=1),
        mk_widget("b", "rect", 160, 20, 120, 80, same, z=1),
        mk_widget("c", "rect", 90, 110, 120, 80, same, z=1),
    ], name="Cache rect 3")
    cases.append((lay, [360, 220], 0))
    changed = rect_props({"fill": "#123", "alpha": 190, "radius": 12, "pattern": "stripes",
                          "pattern_spacing": 30, "pattern_alpha": 120, "outline": "#ff0a2b"})
    lay = mk_layout("landscape", {"type": "color", "value": "#05070c", "fit": "cover"}, [
        mk_widget("a", "rect", 20, 20, 120, 80, same, z=1),
        mk_widget("b", "rect", 160, 20, 120, 80, same, z=1),
        mk_widget("c", "rect", 90, 110, 120, 80, changed, z=2),
    ], name="Cache rect doi props")
    cases.append((lay, [360, 220], 0))

    for ci, (lay, size, t) in enumerate(cases):
        lay["name"] = "Hoa tiết %d" % ci
        add_render_case(rec, lay, {}, None, size, False,
                        round(1766500000.0 + (ci % 13) * 0.5, 3), None, 0)


# ------------------------------------------------------------------ 4) overlay --
def add_overlay_cases(rec, rng, files):
    # 9 ca overlay chi rect/image -> exact=true, mode RGBA
    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", 20, 20, 200, 120, rect_props({"alpha": 120, "radius": 16})),
    ], name="Overlay rect 1")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.1, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", -10, 30, 220, 120,
                  rect_props({"fill": "prism", "gradient": "horizontal", "alpha": 180, "outline": "prism", "glow": 6})),
    ], name="Overlay rect 2")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.2, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", 30, 30, 240, 140,
                  rect_props({"alpha": 140, "pattern": "stripes", "pattern_spacing": 14, "pattern_alpha": 60})),
    ], name="Overlay rect 3")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.3, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", 10, 10, 300, 180,
                  rect_props({"fill": "#112233", "alpha": 120, "pattern": "hex", "pattern_spacing": 7,
                              "pattern_alpha": 60, "accent_line": "top", "accent_color": "prism",
                              "chamfer": 16, "skew": 12})),
    ], name="Overlay rect 4")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.4, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", 40, 20, 200, 120,
                  rect_props({"fill": "#0b0e15", "alpha": 200, "outline": "#ffffff", "glow": 6, "blur": 6})),
    ], name="Overlay rect blur")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.5, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("a", "rect", 20, 20, 120, 80, rect_props({"alpha": 180, "radius": 12}), z=1),
        mk_widget("b", "rect", 180, 100, 120, 80, rect_props({"alpha": 180, "radius": 12}), z=1),
        mk_widget("c", "rect", 60, 130, 160, 60,
                  rect_props({"fill": "#0b0e15", "fill2": "#ff0a2b", "gradient": "diagonal", "alpha": 150}), z=2),
    ], name="Overlay rect 5")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.6, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("i1", "image", 20, 20, 160, 120, {"path": files["bg"], "fit": "cover", "opacity": 100, "radius": 8}),
        mk_widget("r1", "rect", 100, 80, 180, 100, rect_props({"alpha": 120, "radius": 16}), z=1),
    ], name="Overlay image 1")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.7, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("i1", "image", 10, 10, 200, 150, {"path": files["gif"], "fit": "contain", "opacity": 50, "radius": 12}),
        mk_widget("i2", "image", 160, 80, 120, 100, {"path": files["bg5"], "fit": "stretch", "opacity": 100, "radius": 0}),
    ], name="Overlay image gif")
    add_render_case(rec, lay, {}, None, [320, 200], True, 0.10, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("r1", "rect", 0, 0, 40, 24, rect_props({"alpha": 0, "radius": 0}), z=0),
        mk_widget("r2", "rect", 50, 50, 40, 24,
                  rect_props({"pattern": "grid", "pattern_spacing": 4, "pattern_alpha": 120, "radius": 0}), z=1),
    ], name="Overlay rect nho")
    add_render_case(rec, lay, {}, None, [120, 80], True, 1766500000.8, None, 0)

    # 6 ca overlay co widget chu -> exact=false
    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 10, 10, 300, 180, rect_props({"fill": "#0b0e15", "alpha": 120, "radius": 16})),
        mk_widget("t1", "text", 30, 40, 240, 80,
                  {"text": "Overlay tiếng Việt", "size": 32, "font": FONT_LIST[0], "color": "#f4f7fc"}, z=1),
    ], name="Overlay text")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500000.9, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 0, 0, 320, 200, rect_props({"fill": "#0b0e15", "alpha": 150})),
        mk_widget("v1", "value", 30, 50, 240, 100,
                  {"source": "cpu_temp", "label": "Nhiệt CPU", "decimals": 1, "size": 48,
                   "font": FONT_LIST[4], "color": "prism"}, z=1),
    ], name="Overlay value")
    add_render_case(rec, lay, {"cpu_temp": 62.5}, None, [320, 200], True, 1766500001.0, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 20, 40, 280, 120, rect_props({"alpha": 100, "radius": 16})),
        mk_widget("clk1", "clock", 30, 50, 260, 90,
                  {"format": "%H:%M:%S", "size": 56, "align": "center", "valign": "middle",
                   "font": FONT_LIST[3], "color": "#00e5ff"}, z=1),
    ], name="Overlay clock")
    add_render_case(rec, lay, {}, None, [320, 200], True, 1766500001.1, None, 25200)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 10, 60, 300, 70, rect_props({"alpha": 150, "radius": 12})),
        mk_widget("b1", "bar", 20, 70, 280, 50,
                  {"source": "cpu_load", "label": "Tải CPU", "style": "segments", "segments": 16,
                   "prism": True, "color": "#00e5ff"}, z=1),
    ], name="Overlay bar")
    add_render_case(rec, lay, {"cpu_load": 63}, None, [320, 200], True, 1766500001.2, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 40, 20, 240, 160, rect_props({"alpha": 120, "radius": 16})),
        mk_widget("g1", "gauge", 70, 30, 180, 140,
                  {"source": "gpu_temp", "label": "GPU", "min": 0, "max": 100, "style": "segments",
                   "segments": 20, "prism": True, "color": "#00e5ff"}, z=1),
    ], name="Overlay gauge")
    add_render_case(rec, lay, {"gpu_temp": 71.2}, None, [320, 200], True, 1766500001.3, None, 0)

    lay = mk_layout("portrait", {"type": "color", "value": "#000000", "fit": "cover"}, [
        mk_widget("bg", "rect", 10, 20, 300, 160, rect_props({"alpha": 100, "radius": 12})),
        mk_widget("gr1", "graph", 30, 40, 260, 120,
                  {"source": "cpu_temp", "label": "Nhiệt CPU", "font": FONT_LIST[0],
                   "label_font": FONT_LIST[0], "color": "#ff0a2b"}, z=1),
    ], name="Overlay graph")
    hspec = {"cpu_temp": hist_normal("cpu_temp", 30, rng)}
    add_render_case(rec, lay, {"cpu_temp": 62.4}, hspec, [320, 200], True, 1766500001.4, None, 0)


# ------------------------------------------------------------------ 5) widget loi --
def add_error_cases(rec, rng, files):
    good_rect = lambda wid="r1", x=10, y=10, w=220, h=120: mk_widget(
        wid, "rect", x, y, w, h, rect_props({"fill": "#111827", "alpha": 200, "radius": 12}), z=0)

    cases = []
    # 1. value size sai kieu -> bo qua
    cases.append((
        [good_rect(), mk_widget("v1", "value", 20, 20, 180, 80,
                                {"source": "cpu_temp", "size": "abc", "label": "Nhiệt"})],
        {"cpu_temp": 62.5}, None, None,
    ))
    # 2. rect radius sai kieu -> bo qua, con rect tot -> exact=true
    cases.append((
        [good_rect(),
         mk_widget("bad", "rect", 30, 30, 120, 60, {"fill": "#ff0000", "radius": "abc"})],
        {}, None, None,
    ))
    # 3. image thieu file -> khong ve gi; rect tot -> exact=true
    cases.append((
        [good_rect(),
         mk_widget("i1", "image", 20, 20, 120, 80, {"path": "rust/target/parity-turzx/media/missing.png", "fit": "cover"})],
        {}, None, None,
    ))
    # 4. graph line_width sai kieu + history co du lieu -> skip
    cases.append((
        [good_rect(),
         mk_widget("gr1", "graph", 20, 20, 200, 100,
                   {"source": "cpu_temp", "line_width": "abc", "label": "Nhiệt"})],
        {"cpu_temp": 62.5}, {"cpu_temp": hist_normal("cpu_temp", 40, rng)}, None,
    ))
    # 5. gauge thickness sai kieu -> fallback, an chu (show_value/show_label false) -> exact=true
    cases.append((
        [good_rect(),
         mk_widget("g1", "gauge", 30, 10, 140, 140,
                   {"source": "cpu_temp", "thickness": "abc", "show_value": False,
                    "show_label": False, "label": "Nhiệt", "color": "#00e5ff"})],
        {"cpu_temp": 62.5}, None, None,
    ))
    # 6. gauge value_size sai kieu -> skip
    cases.append((
        [good_rect(),
         mk_widget("g1", "gauge", 30, 10, 140, 140,
                   {"source": "cpu_temp", "value_size": "abc", "label": "Nhiệt"})],
        {"cpu_temp": 62.5}, None, None,
    ))
    # 7. bar label_size sai kieu + khong hien chu -> skip, exact=true
    cases.append((
        [good_rect(),
         mk_widget("b1", "bar", 20, 20, 200, 40,
                   {"source": "cpu_load", "label_size": "abc", "show_label": False,
                    "show_value": False, "label": "Tải"})],
        {"cpu_load": 50}, None, None,
    ))
    # 8. text size sai kieu bi skip, con text tot -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("tbad", "text", 20, 10, 180, 50, {"text": "Chữ lỗi", "size": "abc"}),
         mk_widget("tok", "text", 20, 60, 180, 60, {"text": "Vẫn vẽ tiếng Việt", "size": 24, "font": FONT_LIST[0]})],
        {}, None, None,
    ))
    # 9. clock size sai kieu bi skip, con clock tot -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("cbad", "clock", 20, 10, 180, 50, {"format": "%H:%M", "size": "abc"}),
         mk_widget("cok", "clock", 20, 60, 180, 50, {"format": "%H:%M:%S", "size": 28, "align": "center"})],
        {}, None, None,
    ))
    # 10. image thieu + rect radius sai + image tot -> exact=true (chi image/rect)
    cases.append((
        [good_rect(),
         mk_widget("ibad", "image", 0, 0, 80, 60, {"path": "khong_co.png"}),
         mk_widget("rbad", "rect", 20, 20, 100, 60, {"radius": "abc"}),
         mk_widget("iok", "image", 30, 70, 120, 80, {"path": files["bg"], "fit": "contain"})],
        {}, None, None,
    ))
    # 11. graph line_width sai vo huanh rong -> ve "Chua co du lieu" -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("gr1", "graph", 20, 20, 200, 100,
                   {"source": "cpu_temp", "line_width": "abc", "label": "Nhiệt"})],
        {"cpu_temp": 62.5}, {}, None,
    ))
    # 12. widget type la + value thieu du lieu -> "--" -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("x1", "bogus", 0, 0, 50, 50, {"source": "cpu_temp"}),
         mk_widget("v1", "value", 20, 20, 180, 80, {"source": "cpu_temp", "label": "Nhiệt"})],
        {}, None, None,
    ))
    # 13. text chi co khoang trang -> van la chu -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("t1", "text", 20, 20, 180, 60, {"text": "   ", "size": 24})],
        {}, None, None,
    ))
    # 14. bar thieu du lieu + label rong -> "--" -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("b1", "bar", 20, 20, 200, 50,
                   {"source": "cpu_load", "label": "", "show_label": True, "show_value": True})],
        {}, None, None,
    ))
    # 15. text glow sai kieu -> fallback 0, van ve -> exact=false
    cases.append((
        [good_rect(),
         mk_widget("t1", "text", 20, 20, 200, 80,
                   {"text": "Glow sai kiểu", "size": 24, "glow": "abc", "font": FONT_LIST[2]})],
        {}, None, None,
    ))

    for ci, (widgets, data, hspec, labels) in enumerate(cases):
        lay = mk_layout("landscape", {"type": "color", "value": "#05070c", "fit": "cover"},
                        widgets, name="Widget lỗi %d" % ci)
        size = [240, 160] if ci != 9 else [320, 200]
        add_render_case(rec, lay, data, hspec, size, False,
                        1766500000.0 + 100 + ci * 0.5, labels, 0)


# ------------------------------------------------------------------ 6) render_key --
def add_render_key_cases(rec, rng, files):
    clock_layout = lambda fmt, extra=None: mk_layout(
        "landscape", {"type": "color", "value": "#05070c", "fit": "cover"},
        [mk_widget("clk1", "clock", 20, 20, 280, 100, dict({"format": fmt, "size": 48}, **(extra or {})))],
        name="Key clock")
    gif_bg = lambda: {"type": "gif", "value": files["gif"], "fit": "cover"}
    img_widget = lambda wid: mk_widget(
        wid, "image", 20, 20, 160, 120, {"path": files["gif"], "fit": "contain", "opacity": 100})

    cases = []
    # clock: format/t/tz khac nhau
    cases.append((clock_layout("%H:%M"), {}, None, 1766500000.0, 0))
    cases.append((clock_layout("%H:%M:%S"), {}, None, 1766500000.5, 25200))
    cases.append((clock_layout("%A, %d/%m/%Y"), {}, None, 951782400, -28800))
    cases.append((clock_layout("Lúc %H giờ %M"), {}, None, 0, 25200))
    cases.append((clock_layout("%I:%M %p"), {"__x": 1}, None, 1767225599.75, 0))
    # background gif: t khac chon khung khac
    for t in (0.01, 0.10, 0.25):
        cases.append((mk_layout("landscape", gif_bg(), [], name="Key bg gif"), {}, None, t, 0))
    # image widget gif: id cac kieu
    for wid in ("1", "pic", "ảnh", "", 7):
        cases.append((mk_layout("landscape", {"type": "color", "value": "#05070c"}, [img_widget(wid)],
                                name="Key img gif"), {}, None, 0.20, 0))
    # image widget id None (bi bo qua)
    cases.append((mk_layout("landscape", {"type": "color", "value": "#05070c"},
                            [mk_widget("", "image", 20, 20, 100, 80, {"path": files["gif"]})],
                            name="Key img id rong"), {}, None, 0.20, 0))
    # image static
    cases.append((mk_layout("landscape", {"type": "color", "value": "#05070c"},
                            [mk_widget("png1", "image", 20, 20, 100, 80, {"path": files["bg"]})],
                            name="Key img png"), {}, None, 0.20, 0))
    # graph + history (so le 3 chu so, co None)
    g_lay = mk_layout("landscape", {"type": "color", "value": "#05070c"}, [
        mk_widget("gr1", "graph", 20, 20, 260, 120, {"source": "cpu_temp", "label": "Nhiệt"}),
        mk_widget("gr2", "graph", 20, 150, 260, 120, {"source": "gpu_temp", "seconds": 30}),
    ], name="Key graph")
    h1 = {"cpu_temp": [62.123456, 62.5, None, 63.789, 64.0], "gpu_temp": [71.1111, 71.2]}
    cases.append((g_lay, {"cpu_temp": 62.123456, "gpu_temp": 71.111119}, h1, 0.5, 0))
    # quota stale true/false, so le
    q_lay = mk_layout("landscape", {"type": "color", "value": "#0a0f18"}, [
        mk_widget("b1", "bar", 20, 20, 240, 50, {"source": "quota_claude_5h", "label": "Claude"}),
        mk_widget("v1", "value", 20, 80, 240, 90, {"source": "quota_gemini_tuan", "label": "Gemini"}),
        mk_widget("r1", "rect", 0, 0, 50, 20, rect_props({"alpha": 100})),
    ], name="Key quota")
    cases.append((q_lay, {"quota_claude_5h": 42.123456, "quota_gemini_tuan": 58.98765, "quota_stale": True}, None, 1.0, 0))
    cases.append((q_lay, {"quota_claude_5h": 42.123456, "quota_gemini_tuan": 58.98765, "quota_stale": False}, None, 1.0, 0))
    # quota stale voi source khong phai quota
    cases.append((q_lay, {"quota_claude_5h": 42.0, "quota_stale": True}, None, 1.0, 0))
    # data thieu key / rong
    cases.append((q_lay, {}, None, 1.0, 0))
    cases.append((q_lay, {"cpu_temp": 62.4}, None, 1.0, 0))
    # rect/image only
    cases.append((mk_layout("portrait", {"type": "color", "value": "#05070c"}, [
        mk_widget("r1", "rect", 10, 10, 100, 60, rect_props({})),
        mk_widget("i1", "image", 10, 80, 100, 80, {"path": files["bg"]}),
    ], name="Key rect image"), {}, None, 1.0, 0))
    # mix: bg gif + image gif + clock + static image
    mix = mk_layout("landscape", gif_bg(), [
        mk_widget("pic", "image", 20, 20, 160, 120, {"path": files["gif"]}),
        mk_widget("clk1", "clock", 200, 20, 200, 80, {"format": "%Y-%m-%d %H:%M:%S"}),
        mk_widget("png1", "image", 20, 150, 100, 80, {"path": files["bg"]}),
        mk_widget("b1", "bar", 20, 250, 240, 50, {"source": "cpu_load"}),
    ], name="Key mix")
    cases.append((mix, {"cpu_load": 47.1234}, {"cpu_load": []}, 0.15, 25200))
    cases.append((mix, {"cpu_load": 47.1234}, None, 0.25, -28800))
    # empty layout
    cases.append(({"name": "Rỗng", "orient": "landscape", "background": {"type": "color", "value": "#05070c"}, "widgets": []},
                  {}, None, 0.0, 0))
    cases.append(({"name": "Rỗng 2", "orient": "portrait", "widgets": []}, None, None, 0.0, 0))
    # graph seconds lon + history dai 120, co None
    g2 = mk_layout("landscape", {"type": "color", "value": "#05070c"}, [
        mk_widget("gr1", "graph", 10, 10, 300, 150, {"source": "fps", "seconds": 120, "auto_range": False, "min": 0, "max": 200}),
    ], name="Key graph dai")
    cases.append((g2, {"fps": 144.0}, {"fps": [round(140 + (i % 13) * 0.75, 3) for i in range(120)]}, 2.0, 0))
    # bg gif + clock (id khac rong)
    lay = mk_layout("portrait", gif_bg(), [
        mk_widget("clk", "clock", 10, 10, 200, 80, {"format": "%H:%M"}),
        mk_widget("img", "image", 10, 100, 160, 120, {"path": files["gif"]}),
    ], name="Key gif clock")
    cases.append((lay, {}, None, 0.26, 25200))
    cases.append((lay, {}, None, 0.02, -28800))
    # layout thieu orient/name
    cases.append(({"widgets": [mk_widget("v1", "value", 0, 0, 100, 60, {"source": "cpu_temp"})]},
                  {"cpu_temp": 62.3456}, None, 1.0, 0))

    for ci, (lay, data, hspec, t, tz) in enumerate(cases):
        hist_obj, rec_hist = build_history(hspec)
        set_tz(tz)
        try:
            out = TS.render_key(lay, data, hist_obj, t)
        finally:
            reset_tz()
        args = [lay, data, rec_hist, t, int(tz)]
        rec.write("turzx.render_key", args, out)


def add_media_frame_key_cases(rec, rng, files):
    gif_bg = {"type": "gif", "value": files["gif"], "fit": "cover"}
    img_gif = lambda wid: mk_widget(wid, "image", 10, 10, 160, 120, {"path": files["gif"]})
    cases = []
    cases.append(({"name": "gif0", "orient": "landscape", "background": gif_bg, "widgets": []}, 0.01, 0))
    cases.append(({"name": "gif1", "orient": "landscape", "background": gif_bg, "widgets": []}, 0.10, 0))
    cases.append(({"name": "gif2", "orient": "landscape", "background": gif_bg, "widgets": []}, 0.25, 0))
    cases.append(({"name": "img1", "orient": "landscape", "widgets": [img_gif(1)]}, 0.10, 0))
    cases.append(({"name": "img2", "orient": "landscape", "widgets": [img_gif("pic")]}, 0.25, 0))
    cases.append(({"name": "img3", "orient": "landscape", "widgets": [img_gif("")]}, 0.02, 0))
    cases.append(({"name": "img-none", "orient": "landscape", "widgets": [
        mk_widget("", "image", 10, 10, 100, 80, {"path": files["gif"]})]}, 0.20, 0))
    cases.append(({"name": "clk1", "orient": "landscape", "widgets": [
        mk_widget("c1", "clock", 10, 10, 200, 80, {"format": "%H:%M:%S"})]}, 1766500000.5, 25200))
    cases.append(({"name": "clk2", "orient": "landscape", "widgets": [
        mk_widget("c2", "clock", 10, 10, 200, 80, {"format": "%d/%m/%Y %A"})]}, 951782400.25, -28800))
    cases.append(({"name": "clk-none", "orient": "landscape", "widgets": [
        mk_widget("", "clock", 10, 10, 200, 80, {"format": "%H:%M"})]}, 0, 0))
    cases.append(({"name": "mix", "orient": "landscape", "background": gif_bg, "widgets": [
        img_gif("a"), mk_widget("clk", "clock", 0, 0, 200, 80, {"format": "%H:%M"}),
        mk_widget("png", "image", 0, 0, 100, 80, {"path": files["bg"]}),
        mk_widget("zw", "clock", 0, 0, 100, 50, {"format": "%%"}),
    ]}, 0.15, 25200))
    cases.append(({"name": "gif-miss", "orient": "landscape", "background": {
        "type": "gif", "value": "rust/target/parity-turzx/media/nope.gif"}, "widgets": []}, 0.10, 0))
    cases.append(({"name": "empty-clk", "orient": "portrait", "widgets": []}, 1.0, 0))
    cases.append(({"name": "clk-id-int", "orient": "landscape", "widgets": [
        mk_widget("9", "clock", 0, 0, 200, 80, {"format": "%H:%M:%S", "show_label": True, "label": "Giờ"}),
        mk_widget("9", "image", 0, 0, 100, 80, {"path": files["gif"]}),
    ]}, 0.30, -28800))

    for ci, (lay, t, tz) in enumerate(cases):
        set_tz(tz)
        try:
            out = TS._media_frame_key(lay, t)
        finally:
            reset_tz()
        rec.write("turzx.media_frame_key", [lay, t, int(tz)], out)


def add_source_key_cases(rec, rng):
    layouts = []
    # 1. hon hop, trung source
    layouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("v1", "value", 0, 0, 100, 50, {"source": "cpu_temp"}),
        mk_widget("g1", "gauge", 0, 0, 100, 100, {"source": "gpu_temp"}),
        mk_widget("b1", "bar", 0, 0, 100, 30, {"source": "cpu_temp"}),
        mk_widget("gr1", "graph", 0, 0, 100, 80, {"source": "fps"}),
        mk_widget("t1", "text", 0, 0, 100, 50, {"text": "x"}),
        mk_widget("c1", "clock", 0, 0, 100, 50, {"format": "%H:%M"}),
        mk_widget("i1", "image", 0, 0, 100, 50, {"path": "x.png"}),
        mk_widget("r1", "rect", 0, 0, 100, 50, {}),
    ], name="src mix"))
    # 2. rong
    layouts.append(mk_layout("landscape", {"type": "color"}, [], name="src empty"))
    # 3. thieu props / props rong
    layouts.append({"name": "src noprops", "orient": "landscape", "widgets": [
        {"id": "v1", "type": "value", "x": 0, "y": 0, "w": 100, "h": 50},
        {"id": "b1", "type": "bar", "x": 0, "y": 0, "w": 100, "h": 50, "props": {}},
        {"id": "b2", "type": "bar", "x": 0, "y": 0, "w": 100, "h": 50, "props": {"source": ""}},
    ]})
    # 4. source None / so / khong phai chuoi
    layouts.append({"name": "src types", "orient": "landscape", "widgets": [
        {"id": "v1", "type": "value", "policy": "x", "x": 0, "y": 0, "w": 100, "h": 50, "props": {"source": None}},
        {"id": "v2", "type": "value", "x": 0, "y": 0, "w": 100, "h": 50, "props": {"source": 123}},
        {"id": "g1", "type": "gauge", "x": 0, "y": 0, "w": 100, "h": 100, "props": {"source": None}},
        {"id": "b1", "type": "bar", "x": 0, "y": 0, "w": 100, "h": 50, "props": {"source": ""}},
    ]})
    # 5. chi graph
    layouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("gr1", "graph", 0, 0, 100, 80, {"source": "net_rx"}),
        mk_widget("gr2", "graph", 0, 0, 100, 80, {"source": "net_tx"}),
    ], name="src graph only"))
    # 6. type la co source
    layouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("x1", "bogus", 0, 0, 100, 50, {"source": "cpu_temp"}),
        mk_widget("v1", "value", 0, 0, 100, 50, {"source": "ram_used_gb"}),
        mk_widget("v2", "value", 0, 0, 100, 50, {"source": "ram_used_gb"}),
        mk_widget("q1", "bar", 0, 0, 100, 50, {"source": "quota_claude_5h"}),
    ], name="src bogus"))

    for lay in layouts:
        rec.write("turzx.layout_sources", [lay], list(TS.layout_sources(lay)))

    glayouts = []
    glayouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("gr1", "graph", 0, 0, 100, 80, {"source": "cpu_temp"}),
        mk_widget("gr2", "graph", 0, 0, 100, 80, {"source": "gpu_temp"}),
        mk_widget("gr3", "graph", 0, 0, 100, 80, {"source": "cpu_temp"}),
        mk_widget("v1", "value", 0, 0, 100, 50, {"source": "fps"}),
        mk_widget("b1", "bar", 0, 0, 100, 50, {"source": "ram_load"}),
    ], name="gsrc mix"))
    glayouts.append(mk_layout("landscape", {"type": "color"}, [], name="gsrc empty"))
    glayouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("v1", "value", 0, 0, 100, 50, {"source": "cpu_temp"}),
        mk_widget("g1", "gauge", 0, 0, 100, 100, {"source": "gpu_temp"}),
    ], name="gsrc none"))
    glayouts.append({"name": "gsrc noprops", "orient": "landscape", "widgets": [
        {"id": "gr1", "type": "graph", "x": 0, "y": 0, "w": 100, "h": 80},
        {"id": "gr2", "type": "graph", "x": 0, "y": 0, "w": 100, "h": 80, "props": {}},
    ]})
    glayouts.append({"name": "gsrc types", "orient": "landscape", "widgets": [
        {"id": "gr1", "type": "graph", "x": 0, "y": 0, "w": 100, "h": 80, "props": {"source": 123}},
        {"id": "gr2", "type": "graph", "x": 0, "y": 0, "w": 100, "h": 80, "props": {"source": ""}},
        {"id": "gr3", "type": "graph", "x": 0, "y": 0, "w": 100, "h": 80, "props": {"source": None}},
    ]})
    glayouts.append(mk_layout("landscape", {"type": "color"}, [
        mk_widget("gr1", "graph", 0, 0, 100, 80, {"source": "water_temp"}),
        mk_widget("t1", "text", 0, 0, 100, 50, {"text": "x"}),
        mk_widget("gr2", "graph", 0, 0, 100, 80, {"source": "disk_read"}),
    ], name="gsrc last"))

    for lay in glayouts:
        rec.write("turzx.graph_sources", [lay], list(TS.graph_sources(lay)))


# ------------------------------------------------------------------ 7) transport --
def add_transport_cases(rec, rng, files):
    for (w, h), rel in files["transport"].items():
        with Image.open(os.path.join(ROOT, rel)) as opened:
            src = opened.convert("RGBA")
        for rotate in (0, 90, 180, 270):
            im = TS.transport_image(src, rotate)
            rec.write("turzx.transport_image", [rel, int(rotate)], img_out(im, True))
    small = files["transport"][(64, 48)]
    with Image.open(os.path.join(ROOT, small)) as opened:
        src = opened.convert("RGBA")
    for rotate in (45, -90, 360, 720):
        im = TS.transport_image(src, rotate)
        rec.write("turzx.transport_image", [small, int(rotate)], img_out(im, True))


# ------------------------------------------------------------------ 8) video_first_frame --
def add_video_cases(rec, rng, files):
    real_rel = "turzx/assets/bg_rog.h264"
    real_abs = os.path.join(ROOT, real_rel)
    if TS.find_ffmpeg() and os.path.isfile(real_abs):
        img = TS.video_first_frame(real_rel)
        if img is not None:
            rec.write("turzx.video_first_frame", [real_rel], img_out(img, True))
        else:
            rec.write("turzx.video_first_frame", [real_rel], None)
    img = TS.video_first_frame("turzx/assets/khong_ton_tai.h264")
    rec.write("turzx.video_first_frame", ["turzx/assets/khong_ton_tai.h264"],
              img_out(img, True) if img is not None else None)
    junk_rel = files["junk_h264"]
    img = TS.video_first_frame(junk_rel)
    rec.write("turzx.video_first_frame", [junk_rel],
              img_out(img, True) if img is not None else None)


# ---------------------------------------------------------------------- main --
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()

    started = time.time()
    reset_tz()
    seed = int(ns.seed)
    files = gen_media(seed)
    os.makedirs(OUT_DIR, exist_ok=True)

    # Moi nhom mot rng rieng tu seed ^ hang so -> deterministic, khong phu thuoc thu tu.
    out_dir_abs = os.path.dirname(os.path.abspath(ns.out))
    if out_dir_abs:
        os.makedirs(out_dir_abs, exist_ok=True)
    with open(os.path.join(ROOT, ns.out) if not os.path.isabs(ns.out) else ns.out,
              "w", encoding="utf-8", newline="\n") as fh:
        rec = Rec(fh, seed)
        add_templates(rec, random.Random(seed ^ 0x1001), files)
        add_text_cases(rec, random.Random(seed ^ 0x2001), files)
        add_value_cases(rec, random.Random(seed ^ 0x2002), files)
        add_gauge_cases(rec, random.Random(seed ^ 0x2003), files)
        add_bar_cases(rec, random.Random(seed ^ 0x2004), files)
        add_graph_cases(rec, random.Random(seed ^ 0x2005), files)
        add_clock_cases(rec, random.Random(seed ^ 0x2006), files)
        add_image_cases(rec, random.Random(seed ^ 0x2007), files)
        add_rect_cases(rec, random.Random(seed ^ 0x2008), files)
        add_background_cases(rec, random.Random(seed ^ 0x3001), files)
        add_pattern_cases(rec, random.Random(seed ^ 0x3002), files)
        add_overlay_cases(rec, random.Random(seed ^ 0x3003), files)
        add_error_cases(rec, random.Random(seed ^ 0x3004), files)
        add_render_key_cases(rec, random.Random(seed ^ 0x4001), files)
        add_media_frame_key_cases(rec, random.Random(seed ^ 0x4002), files)
        add_source_key_cases(rec, random.Random(seed ^ 0x4003))
        add_transport_cases(rec, random.Random(seed ^ 0x5001), files)
        add_video_cases(rec, random.Random(seed ^ 0x5002), files)

    total = sum(rec.counts.values())
    elapsed = time.time() - started
    out_path = ns.out if os.path.isabs(ns.out) else os.path.join(ROOT, ns.out)
    size = os.path.getsize(out_path) if os.path.isfile(out_path) else -1
    print("ghi %d dong (seed %d) -> %s (%.1f KB, %.1f giay)" % (total, seed, ns.out, size / 1024.0, elapsed))
    for fn, n in sorted(rec.counts.items()):
        print("  %-24s %d" % (fn, n))


if __name__ == "__main__":
    main()
