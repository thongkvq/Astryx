#!/usr/bin/env python3
"""Ghi mau hanh vi HTTP cua `AstryxHttpServer` that (astryx_api.py).

Cach goi: python3 parity/record_http_previews.py --seed N --out parity/http_previews.jsonl

- Moi ca gui mot GET toi server that tren fake controller co du lieu co dinh.
- State day du duoc ghi kem trong `args[1]` de Rust ap dung lai.
- Anh nguon/thumbnail nguoi dung nam trong rust/target/parity-http-previews/
  (khong vao git); anh tham chieu PNG cua tung ca la c%04d.png.
- Moi dong JSONL: {"fn":"http","args":[<path>, <state>], "out": {...}}.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import http.client
import io
import json
import os
import shutil
import sys
import threading
import types
from urllib.parse import quote

from PIL import Image, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.path.join(ROOT, "rust", "target", "parity-http-previews")
SRC_DIR = os.path.join(TARGET, "src")
FONT_DIR = os.path.join(TARGET, "fonts")
APP_DATA = os.path.join(TARGET, "appdata")
USER_DIR = os.path.join(APP_DATA, "RogLcdStudio", "thumbs")

os.environ["APPDATA"] = APP_DATA
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
os.chdir(ROOT)

# ---------------------------------------------------------------- font patch
_ORIG_TRUETYPE = ImageFont.truetype


def _truetype_basic(font=None, size=10, *args, **kwargs):
    kwargs.setdefault("layout_engine", ImageFont.Layout.BASIC)
    if isinstance(font, (str, bytes, os.PathLike)):
        name = os.fspath(font)
        if isinstance(name, bytes):
            try:
                name = name.decode()
            except Exception:
                name = None
        if isinstance(name, str) and not os.path.isabs(name):
            cand = os.path.join(FONT_DIR, name)
            if os.path.exists(cand):
                font = cand
    return _ORIG_TRUETYPE(font, size, *args, **kwargs)


ImageFont.truetype = _truetype_basic

# Import sau khi patch font / APPDATA.
import astryx_api as AA  # noqa: E402
import ui_extras as UX  # noqa: E402


class _FixedTime:
    now = 0.0

    @classmethod
    def monotonic(cls):
        return cls.now


AA.time = _FixedTime


# ---------------------------------------------------------------- paths
def rel(p):
    return os.path.relpath(p, ROOT).replace(os.sep, "/")


SRC_REL = rel(SRC_DIR)
MISSING = SRC_REL + "/khong_co.png"
CORRUPT = SRC_REL + "/corrupt.png"
CORRUPT_GIF = SRC_REL + "/corrupt.gif"
EMPTY = SRC_REL + "/empty.png"
ANIM_GIF = SRC_REL + "/anim_src.gif"
PET_GIF = "assets/vga_lcd/pet_ice.gif"


# ---------------------------------------------------------------- source imgs
def xorshift_bytes(seed, n):
    x = seed & 0xFFFFFFFF
    if x == 0:
        x = 0x12345678
    out = bytearray(n)
    for i in range(n):
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        x &= 0xFFFFFFFF
        out[i] = x & 0xFF
    return bytes(out)


def make_img(mode, w, h, seed, alpha_pattern=False):
    ch = {"L": 1, "RGB": 3, "RGBA": 4}[mode]
    raw = bytearray(xorshift_bytes(seed, w * h * ch))
    if alpha_pattern and mode == "RGBA":
        for y in range(h):
            for x in range(w):
                off = (y * w + x) * 4 + 3
                raw[off] = (0, 64, 128, 192, 255)[(x // 3 + y // 2) % 5]
    return Image.frombytes(mode, (w, h), bytes(raw))


def build_sources(seed):
    os.makedirs(SRC_DIR, exist_ok=True)
    paths = {}
    specs = [
        ("rgb_land", "RGB", 64, 40, seed * 11 + 1, False),
        ("rgb_port", "RGB", 40, 64, seed * 11 + 2, False),
        ("rgba_land", "RGBA", 64, 40, seed * 11 + 4, True),
        ("l_gray", "L", 50, 30, seed * 11 + 6, False),
    ]
    for name, mode, w, h, sd, ap in specs:
        im = make_img(mode, w, h, sd, ap)
        p = os.path.join(SRC_DIR, name + ".png")
        im.save(p, format="PNG")
        paths[name] = rel(p)

    # JPEG thuong 64x40
    jp = os.path.join(SRC_DIR, "img.jpg")
    make_img("RGB", 64, 40, seed * 11 + 22, False).save(
        jp, format="JPEG", quality=88, subsampling=2
    )
    paths["jpg"] = rel(jp)

    # JPEG EXIF orientation 1..8 (48x32)
    base = make_img("RGB", 48, 32, seed * 11 + 20, False)
    for o in range(1, 9):
        ex = Image.Exif()
        ex[0x0112] = o
        p = os.path.join(SRC_DIR, "exif_%d.jpg" % o)
        base.save(p, format="JPEG", quality=90, subsampling=2, exif=ex)
        paths["exif_%d" % o] = rel(p)

    # WebP lossy 64x40
    wp = os.path.join(SRC_DIR, "img.webp")
    make_img("RGB", 64, 40, seed * 11 + 21, False).save(
        wp, format="WEBP", quality=80
    )
    paths["webp"] = rel(wp)

    # GIF dong (6 khung, seed chi phoi noi dung)
    frames = [
        make_img("RGB", 64, 40, seed * 11 + 30 + i, False) for i in range(6)
    ]
    gp = os.path.join(SRC_DIR, "anim_src.gif")
    frames[0].save(
        gp,
        format="GIF",
        save_all=True,
        append_images=frames[1:],
        duration=80,
        loop=0,
    )
    paths["anim_gif"] = rel(gp)

    # Tep hong / rong
    for name, data in [
        ("corrupt.png", b"day khong phai anh"),
        ("corrupt.gif", b"GIF89a hong"),
        ("empty.png", b""),
    ]:
        with open(os.path.join(SRC_DIR, name), "wb") as f:
            f.write(data)
    paths["corrupt"] = CORRUPT
    paths["corrupt_gif"] = CORRUPT_GIF
    paths["empty"] = EMPTY
    paths["missing"] = MISSING
    return paths


# ---------------------------------------------------------------- fake ctrl
DRAFT = {
    "mode": 4,
    "mode_index": 0,
    "theme": 0,
    "image_path": "",
    "image_fit": "cover",
    "image_rotate": 0,
}
SAMPLE1 = {
    "temp": 61.7,
    "clk": 2715.0,
    "use": 98.4,
    "fan": 1450.0,
    "mclk": 11201.0,
    "mu": 12.3,
    "pw": 240.0,
}
SAMPLE0 = {
    "temp": 0.0,
    "clk": 0.0,
    "use": 0.0,
    "fan": 0.0,
    "mclk": 0.0,
    "mu": 0.0,
    "pw": 0.0,
}
SAMPLE_NONE = {"temp": None}


class Fake:
    def __init__(self):
        self._render_lock = threading.RLock()
        self._lock = self._render_lock
        self._t0 = 0.0
        self._mb_draft = dict(DRAFT)
        self._mb_rows = []
        self._cpu_temp = None
        self._ram_temp = None
        self._thumb_cache = {}
        self._gif_cache = {}
        self._faith_cache = {}
        self._hero_faith_cache = {}
        self._viewset = None
        self._side_base_rgba = None
        self.cfg = {}
        self._gpu_sample = {}
        self._vga_lcd_on = True
        self._vga_draft_override = None
        for name in (
            "render_mb_thumb",
            "render_mb_lcd",
            "render_mb_image_preview",
            "render_vga_thumb",
            "render_vga_lcd",
            "render_vga_hero",
            "_render_vga_lcd_pil",
            "_get_gif_frames",
            "_faith_masks",
        ):
            setattr(
                self,
                name,
                types.MethodType(getattr(AA.AstryxController, name), self),
            )

    def _encode_img(self, im, fmt="PNG", quality=88):
        return AA.AstryxController._encode_img(im, fmt, quality)


def mkstate(
    cfg=None,
    draft=None,
    rows=None,
    cpu_temp=None,
    ram_temp=None,
    gpu_sample=None,
    vga_lcd_on=True,
    vga_override=None,
    elapsed=0.0,
):
    d = dict(DRAFT)
    if draft:
        d.update(draft)
    return {
        "cfg": copy.deepcopy(cfg) if cfg is not None else {},
        "mb_draft": d,
        "mb_rows": [[str(a), str(b)] for a, b in (rows or [])],
        "cpu_temp": cpu_temp,
        "ram_temp": ram_temp,
        "gpu_sample": dict(SAMPLE1 if gpu_sample is None else gpu_sample),
        "vga_lcd_on": bool(vga_lcd_on),
        "vga_override": vga_override,
        "elapsed": float(elapsed),
    }


def apply_state(fake, st):
    fake.cfg = copy.deepcopy(st["cfg"])
    fake._mb_draft = dict(st["mb_draft"])
    fake._mb_rows = [tuple(r) for r in st["mb_rows"]]
    fake._cpu_temp = st["cpu_temp"]
    fake._ram_temp = st["ram_temp"]
    fake._gpu_sample = dict(st["gpu_sample"])
    fake._vga_lcd_on = bool(st["vga_lcd_on"])
    fake._vga_draft_override = st["vga_override"]
    fake._t0 = 0.0
    AA.time.now = float(st["elapsed"])


# ---------------------------------------------------------------- http / rec
def http_get(port, path):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
    try:
        conn.request("GET", path, headers={"Connection": "close"})
        resp = conn.getresponse()
        body = resp.read()
        status = resp.status
        ctype = resp.getheader("Content-Type")
        cache = resp.getheader("Cache-Control")
    finally:
        conn.close()
    return status, {"content-type": ctype, "cache-control": cache}, body


class Rec:
    def __init__(self, fh):
        self.fh = fh
        self.idx = 0

    def add(self, path, state, out):
        obj = {"fn": "http", "args": [path, state], "out": out}
        self.fh.write(
            json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n"
        )
        self.idx += 1


def send(rec, fake, port, path, st, text=False, lossy_src=False):
    apply_state(fake, st)
    status, headers, body = http_get(port, path)
    ctype = headers["content-type"] or ""
    out = {"status": status, "headers": headers}
    if ctype.startswith("image/"):
        im = Image.open(io.BytesIO(body))
        im.load()
        ref = "c%04d.png" % (rec.idx + 1)
        im.save(os.path.join(TARGET, ref), format="PNG")
        if ctype == "image/jpeg":
            fmt = "jpeg"
        elif ctype == "image/png":
            fmt = "png"
        else:
            fmt = ctype.split("/", 1)[1]
        out["image"] = {
            "mode": im.mode,
            "w": im.width,
            "h": im.height,
            "fmt": fmt,
            "ref": ref,
            "sha256": hashlib.sha256(im.tobytes()).hexdigest(),
            "text": bool(text),
            "lossy": bool(ctype == "image/jpeg" or lossy_src),
        }
    else:
        bs = body.decode("utf-8")
        out["body"] = bs
        out["body_exact"] = bool(
            status == 404
            or (status == 500 and bs.startswith("invalid literal for int()"))
        )
    rec.add(path, st, out)


def qpath(base, params):
    if not params:
        return base
    q = "&".join(
        "%s=%s" % (quote(str(k), safe=""), quote(str(v), safe="/"))
        for k, v in params
    )
    return base + "?" + q


# ---------------------------------------------------------------- groups
def group_thumbs(rec, fake, port):
    st = mkstate()
    base = "/api/thumb/mb/"
    for idx in range(5):
        send(rec, fake, port, base + "hw/%d" % idx, st, text=False)
    for idx in range(5):
        send(rec, fake, port, base + "wall/%d" % idx, st, text=False)
    send(rec, fake, port, base + "wall/99", st, text=True)
    send(rec, fake, port, base + "anim/0", st, text=False)
    send(rec, fake, port, base + "anim/1", st, text=False)
    send(rec, fake, port, base + "anim/2", st, text=True)
    send(rec, fake, port, base + "anim/99", st, text=True)
    send(rec, fake, port, base + "slot/0", st, text=True)
    send(rec, fake, port, base + "slot/5", st, text=False)
    send(rec, fake, port, base + "slot/6", st, text=False)
    send(rec, fake, port, base + "slot/9", st, text=True)
    send(rec, fake, port, base + "wall/2", st, text=False)
    send(rec, fake, port, base + "anim/1", st, text=False)
    send(rec, fake, port, base + "wall/999999999999", st, text=True)
    send(rec, fake, port, base + "bogus/0", st)
    send(rec, fake, port, base + "wall/abc", st)
    send(rec, fake, port, base + "wall/-1", st)
    send(rec, fake, port, base + "wall/1/extra", st)
    send(rec, fake, port, "/api/thumb/mb/wall", st)


def group_mb_lcd(rec, fake, port, src):
    base = "/api/preview/mb_lcd"

    def add(params, text=False, draft=None, rows=None, cpu_temp=None, ram_temp=None,
            elapsed=0.0):
        st = mkstate(
            draft=draft,
            rows=rows,
            cpu_temp=cpu_temp,
            ram_temp=ram_temp,
            elapsed=elapsed,
        )
        send(rec, fake, port, qpath(base, params), st, text=text)

    # mac dinh (draft mode 4 HWMON)
    add([], text=True)

    # mode 0 off
    add([], text=False, draft={"mode": 0})

    # HWMON mode 4: theme 0..3, rows rong / so / nhieu dong
    hm = [
        (0, [], None, None),
        (1, [], 54.5, 42.25),
        (2, [], 61.3, 42.0),
        (3, [], None, None),
        (1, [("CPU", "61.7C"), ("GPU", "59.4C"), ("RAM", "42C"),
             ("SSD", "38C"), ("FAN", "1200")], None, None),
        (3, [("CPU", "61.7C"), ("GPU", "59.4C"), ("RAM", "42C"),
             ("SSD", "38C"), ("FAN", "1200")], None, None),
        (0, [("CPU", "1"), ("GPU", "2"), ("RAM", "3"), ("SSD", "4"),
             ("FAN", "5"), ("PUMP", "6"), ("W", "7")], None, None),
        (0, [("", ""), ("CPU", "")], None, None),
    ]
    for theme, rows, ct, rt in hm:
        add([], text=True, draft={"mode": 4, "theme": theme}, rows=rows,
            cpu_temp=ct, ram_temp=rt)

    # mode 1 wallpaper idx 0..4, 99
    for idx in [0, 1, 2, 3, 4, 99]:
        add([], text=(idx == 99), draft={"mode": 1, "mode_index": idx})

    # mode 3 anim
    anim_cases = [
        (0, 0.0), (0, 0.125), (0, 0.3), (0, 0.5), (0, 1.0),
        (1, 0.0), (1, 0.125), (1, 0.5),
        (2, 0.0), (2, 0.5),
        (99, 0.5),
    ]
    for idx, el in anim_cases:
        add([], text=(idx >= 2), draft={"mode": 3, "mode_index": idx},
            elapsed=el)

    # mode 2 slot
    slot_cases = [
        (0, src["rgb_land"], "cover", 0, False),
        (0, src["rgb_port"], "fit", 90, False),
        (0, src["rgba_land"], "stretch", 30, False),
        (0, src["exif_6"], "cover", 0, False),
        (0, src["webp"], "fit", 0, False),
        (0, src["jpg"], "bogus", 180, False),
        (0, MISSING, "cover", 0, True),
        (0, CORRUPT, "cover", 0, True),
        (5, src["rgb_land"], "cover", 0, False),
        (6, src["rgb_port"], "fit", 90, False),
        (9, src["rgb_land"], "cover", 0, False),
    ]
    for idx, ip, fit, rot, txt in slot_cases:
        add([], text=txt, draft={
            "mode": 2, "mode_index": idx, "image_path": ip,
            "image_fit": fit, "image_rotate": rot,
        })

    # override query mode/idx/theme
    ov_draft = {"mode": 4, "mode_index": 0, "theme": 0,
                "image_path": src["rgb_land"]}
    add([("mode", 0), ("idx", 0), ("theme", 0)], text=False, draft=ov_draft)
    add([("mode", 1), ("idx", 2), ("theme", 0)], text=False, draft=ov_draft)
    add([("mode", 4), ("idx", 0), ("theme", 2)], text=True, draft=ov_draft)
    add([("mode", 2), ("idx", 5), ("theme", 0)], text=False, draft=ov_draft)

    # tham so la / thieu / bo rong
    add([("mode", "abc")], text=True, draft={"mode": 4})
    add([("mode", -1)], text=False, draft={"mode": 1, "mode_index": 0})
    add([("mode", 999999999999)], text=False, draft={"mode": 4})
    add([("mode", ""), ("idx", ""), ("theme", "")], text=True,
        draft={"mode": 4})
    add([("idx", "abc")], text=True, draft={"mode": 4})
    add([("foo", "bar")], text=True, draft={"mode": 4})
    add([("mode", 4), ("theme", 99999)], text=True, draft={"mode": 4})

    # draft mode la
    for m in [5, 8, -1]:
        add([], text=False, draft={"mode": m})


def group_mb_image(rec, fake, port, src):
    base = "/api/preview/mb_image"

    def add(params, text=False):
        st = mkstate()
        send(rec, fake, port, qpath(base, params), st, text=text)

    combos = [
        (src["rgb_land"], "cover", 0),
        (src["rgb_land"], "fit", 90),
        (src["rgb_land"], "stretch", 30),
        (src["rgb_land"], "bogus", 180),
        (src["rgb_land"], "cover", -90),
        (src["jpg"], "cover", 0),
        (src["jpg"], "fit", 90),
        (src["jpg"], "stretch", 30),
        (src["webp"], "cover", 0),
        (src["webp"], "fit", 90),
        (src["exif_6"], "cover", 0),
        (src["exif_6"], "fit", 90),
        (src["l_gray"], "cover", 0),
        (MISSING, "cover", 0),
        (MISSING, "fit", 90),
        (MISSING, "stretch", 30),
        (CORRUPT, "cover", 0),
        (CORRUPT, "fit", 90),
        (EMPTY, "cover", 0),
    ]
    for p, fit, rot in combos:
        add([("path", p), ("fit", fit), ("rotate", rot)])

    # thieu path / fit / rotate
    add([])
    add([("path", src["rgb_land"]), ("rotate", 0)])
    add([("path", src["rgb_land"]), ("fit", "fit")])

    # rotate dac biet
    add([("path", src["rgb_land"]), ("fit", "cover"), ("rotate", "abc")])
    add([("path", src["rgb_land"]), ("fit", "cover"), ("rotate", "1.5")])
    add([("path", src["rgb_land"]), ("fit", "cover"), ("rotate", "")])
    add([("path", src["rgb_land"]), ("fit", "cover"), ("rotate", "1_0")])
    add([("path", src["rgb_land"]), ("fit", "cover"), ("rotate", " 5 ")])


def group_vga_thumb(rec, fake, port):
    st = mkstate()
    base = "/api/thumb/vga/"
    for m in list(range(8)) + [7, 99]:
        send(rec, fake, port, base + str(m), st, text=False)
    send(rec, fake, port, base + "abc", st)
    send(rec, fake, port, base + "-1", st)
    send(rec, fake, port, base + "0/x", st)
    send(rec, fake, port, base, st)
    send(rec, fake, port, "/api/thumb/vga", st)


def group_vga_lcd(rec, fake, port, src):
    base = "/api/preview/vga_lcd"

    def add(cfg, text=False, sample=None, on=True, ov=None, elapsed=0.0,
            params=None, lossy_src=False):
        st = mkstate(
            cfg=cfg,
            gpu_sample=sample,
            vga_lcd_on=on,
            vga_override=ov,
            elapsed=elapsed,
        )
        send(rec, fake, port, qpath(base, params or []), st, text=text,
             lossy_src=lossy_src)

    # tat man
    add({}, text=False, on=False)

    # mode 0/1/2: Faith + dash
    dash_cases = [
        (0, 0.0, SAMPLE1),
        (0x01, 0.0, SAMPLE1),
        (0x01, 3.0, SAMPLE1),
        (0x80, 0.0, SAMPLE1),
        (0x81, 0.0, SAMPLE1),
        (0x81, 3.0, SAMPLE_NONE),
        (0x81, 7.0, SAMPLE1),
        (0xFF, 0.0, SAMPLE1),
        (0x2A, 3.0, SAMPLE1),
        (0x81, 0.0, SAMPLE0),
    ]
    for m in (0, 1, 2):
        for mask, el, smp in dash_cases:
            cfg = {"gpu": {"lcd_mode": m, "dash_mask": mask,
                           "dash_interval": 3}}
            add(cfg, text=True, sample=smp, elapsed=el)

    # mode 3 anh tinh
    img_cases = [
        (src["rgb_land"], "cover", False, False),
        (src["rgb_land"], "fit", False, False),
        (src["rgb_land"], "stretch", False, False),
        (src["jpg"], "cover", False, True),
        (src["jpg"], "fit", False, True),
        (src["webp"], "cover", False, True),
        (src["webp"], "fit", False, True),
        (src["exif_6"], "cover", False, True),
        (src["exif_6"], "fit", False, True),
        (MISSING, "cover", True, False),
        (CORRUPT, "cover", True, False),
    ]
    for p, fit, txt, lossy in img_cases:
        cfg = {"gpu": {"lcd_mode": 3, "image": p, "fit": fit}}
        add(cfg, text=txt, lossy_src=lossy)

    # mode 4 chu
    txt_cases = [
        ("ROG", 40, True, 0.0),
        ("AORUS", 32, True, 0.25),
        ("Tiếng Việt\n25°C", 24, True, 0.5),
        ("", 40, True, 0.0),
        ("ROG|5090", 20, False, 0.0),
        ("ABC", 80, True, 0.125),
        ("Test", 40, False, 0.7),
        ("Ộ", 40, True, 0.9),
    ]
    for txt, size, rb, el in txt_cases:
        cfg = {"gpu": {"lcd_mode": 4, "text": txt, "text_size": size,
                       "rainbow": rb}}
        add(cfg, text=True, elapsed=el)

    # mode 5 gif
    gif_cases = [
        (src["anim_gif"], "cover", 0.0, False),
        (src["anim_gif"], "fit", 0.2, False),
        (src["anim_gif"], "stretch", 0.5, False),
        (PET_GIF, "cover", 0.3, False),
        (PET_GIF, "fit", 0.0, False),
        (MISSING, "cover", 0.0, True),
        (CORRUPT_GIF, "cover", 0.0, True),
    ]
    for p, fit, el, txt in gif_cases:
        cfg = {"gpu": {"lcd_mode": 5, "gif": p, "fit": fit}}
        add(cfg, text=txt, elapsed=el)

    # mode 6 pet
    for el in [0.0, 0.125, 0.5, 1.0]:
        add({"gpu": {"lcd_mode": 6}}, text=False, elapsed=el)

    # mode 7 carousel (cfg du tai nguyen cho mode con 3, 4, 5)
    car_cfg = {"image": src["rgb_land"], "fit": "cover",
               "gif": src["anim_gif"], "text": "ROG"}
    car_cases = [
        ([0, 3, 5], 5, 0.0, True),
        ([0, 3, 5], 5, 3.0, True),
        ([0, 3, 5], 5, 6.0, False),
        ([3, 5], 2, 0.0, False),
        ([3, 5], 2, 2.0, False),
        ([], 5, 0.0, True),
        ([9, 3], 5, 0.0, False),
        ([7], 5, 0.0, True),
        ([4, 3], 1, 0.0, True),
        ([4, 3], 1, 1.0, False),
    ]
    for car, iv, el, txt in car_cases:
        cfg = {"gpu": dict(car_cfg, lcd_mode=7, carousel=car,
                           carousel_interval=iv)}
        add(cfg, text=txt, elapsed=el)

    # override query mode=0..7
    full_cfg = {"gpu": {
        "lcd_mode": 5, "image": src["rgb_land"], "fit": "cover",
        "gif": src["anim_gif"], "text": "ROG", "text_size": 40,
        "rainbow": False, "carousel": [0, 3, 5], "carousel_interval": 5,
        "dash_mask": 0x81, "dash_interval": 3,
    }}
    for m in range(8):
        add(full_cfg, text=(m in (0, 1, 2, 4, 7)), params=[("mode", m)])

    # override query mode la / sai / am
    add({"gpu": {"lcd_mode": 3, "image": src["rgb_land"], "fit": "cover"}},
        text=False, params=[("mode", "abc")])
    add({"gpu": {"lcd_mode": 0}}, text=True,
        params=[("mode", 999999999999)])
    add({"gpu": {"lcd_mode": 4, "text": "ROG", "text_size": 40,
                 "rainbow": False}}, text=True, params=[("mode", -1)])

    # vga_override
    ov_cfg = {"gpu": {"lcd_mode": 0, "image": src["rgb_land"],
                      "fit": "cover", "gif": src["anim_gif"],
                      "text": "ROG", "text_size": 40, "rainbow": False,
                      "dash_mask": 0x81, "dash_interval": 3}}
    add(ov_cfg, text=False, ov="image")
    add(ov_cfg, text=True, ov="text")
    add(ov_cfg, text=False, ov="gif")
    add(ov_cfg, text=True, ov="zzz")
    add({"gpu": {"lcd_mode": 9}}, text=True, ov=None)

    # cfg gpu hong -> 500
    add({"gpu": "hong"}, text=False)


def group_vga_hero(rec, fake, port):
    base = "/api/preview/vga_hero"

    def add(params):
        st = mkstate()
        send(rec, fake, port, qpath(base, params), st, text=False)

    add([("view", "side"), ("sel", "none"), ("w", 860)])
    add([("view", "front"), ("sel", "none"), ("w", 860)])
    add([("view", "back"), ("sel", "none"), ("w", 860)])
    add([("view", "other"), ("sel", "none"), ("w", 860)])
    add([("view", "side"), ("sel", "led0"), ("w", 860)])
    add([("view", "side"), ("sel", "led3"), ("w", 860)])
    add([("view", "side"), ("sel", "lcd"), ("w", 860)])
    for w in [320, 1400, 200, 2000, -100, 0]:
        add([("view", "side"), ("sel", "none"), ("w", w)])
    add([])
    add([("view", "side")])
    add([("view", "side"), ("sel", "none")])
    add([("w", "abc")])
    add([("w", "1.5")])
    add([("w", "")])
    add([("view", ""), ("sel", ""), ("w", "")])


def group_paths(rec, fake, port):
    st = mkstate()
    for p in [
        "/khong_co",
        "/api/preview/khong_co",
        "/api/thumb/xx/0",
        "/api/preview/mb_lcd/extra",
    ]:
        send(rec, fake, port, p, st)


# ---------------------------------------------------------------- main
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()
    out_path = ns.out
    if not os.path.isabs(out_path):
        out_path = os.path.join(ROOT, out_path)

    shutil.rmtree(TARGET, ignore_errors=True)
    for d in (SRC_DIR, FONT_DIR, APP_DATA, USER_DIR):
        os.makedirs(d, exist_ok=True)

    font_map = {
        "segoeuib.ttf": "turzx/fonts/ChakraPetch-Bold.ttf",
        "segoeui.ttf": "turzx/fonts/BeVietnamPro-Regular.ttf",
        "arialbd.ttf": "turzx/fonts/BeVietnamPro-Bold.ttf",
        "arial.ttf": "turzx/fonts/BeVietnamPro-SemiBold.ttf",
        "DejaVuSans-Bold.ttf": "turzx/fonts/ChakraPetch-SemiBold.ttf",
        "DejaVuSans.ttf": "turzx/fonts/BeVietnamPro-SemiBold.ttf",
        "DejaVuSansCondensed-Bold.ttf": "turzx/fonts/ChakraPetch-Bold.ttf",
        "bahnschrift.ttf": "turzx/fonts/ChakraPetch-SemiBold.ttf",
    }
    for name, sp in font_map.items():
        shutil.copyfile(os.path.join(ROOT, sp), os.path.join(FONT_DIR, name))

    src = build_sources(ns.seed)

    # Thumbnail nguoi dung (ghi vao APPDATA/RogLcdStudio/thumbs).
    for kind, idx, p in [
        ("slot", 5, src["rgb_land"]),
        ("slot", 6, src["jpg"]),
        ("wall", 2, src["rgba_land"]),
        ("anim", 1, src["rgb_land"]),
    ]:
        with Image.open(p) as im:
            UX.save_thumb(kind, idx, im)

    fake = Fake()
    srv = AA.AstryxHttpServer(fake)
    _url = srv.start()
    port = srv.port
    try:
        with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
            rec = Rec(fh)
            group_thumbs(rec, fake, port)
            group_mb_lcd(rec, fake, port, src)
            group_mb_image(rec, fake, port, src)
            group_vga_thumb(rec, fake, port)
            group_vga_lcd(rec, fake, port, src)
            group_vga_hero(rec, fake, port)
            group_paths(rec, fake, port)
    finally:
        srv.stop()
    print("ghi %d dong -> %s" % (rec.idx, out_path))


if __name__ == "__main__":
    main()
