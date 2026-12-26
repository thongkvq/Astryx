#!/usr/bin/env python3
"""Ghi mau hanh vi Python cho anh xem truoc (`parity/preview.jsonl`).

Cach goi: python3 parity/record_preview.py --seed N --out parity/preview.jsonl

- Goi ham that cua AstryxController tren doi tuong gia (chi co thuoc tinh
  can dung, khong mo thiet bi).
- Ep ImageFont.Layout.BASIC nhu record_text.py.
- Font Windows duoc thay bang anh alias trong rust/target/parity-preview/fonts
  (thu muc nay khong vao git); test Rust tim font trong cung thu muc.
- Anh nguon, anh tham chieu PNG nam trong rust/target/parity-preview/.
- Moi dong JSON: {"fn","args","out"} hoac {"fn","args","err"}.
  Anh ra mo ta mode/w/h/sha256; `fmt`/`quality` neu ham ma hoa; `ref` la
  PNG tham chieu (ca co chu hoac nguon JPEG/WebP); `text`/`lossy` la co
  nguong so sanh.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import random
import shutil
import sys
import threading
import types
import io

from PIL import Image, ImageDraw, ImageFont, ImageOps

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.path.join(ROOT, "rust", "target", "parity-preview")
SRC_DIR = os.path.join(TARGET, "src")
FONT_DIR = os.path.join(TARGET, "fonts")
APP_DATA = os.path.join(TARGET, "appdata")
USER_DIR = os.path.join(APP_DATA, "RogLcdStudio", "thumbs")
MISSING = "rust/target/parity-preview/src/khong_co.png"
CORRUPT = "rust/target/parity-preview/src/corrupt.png"
CORRUPT_GIF = "rust/target/parity-preview/src/corrupt.gif"
EMPTY = "rust/target/parity-preview/src/empty.png"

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
import aorus_gpu as G  # noqa: E402
import rog_lcd as RL  # noqa: E402
import ui_extras as UX  # noqa: E402
import vga_demo as VD  # noqa: E402


class _FixedTime:
    now = 0.0

    @classmethod
    def monotonic(cls):
        return cls.now


AA.time = _FixedTime


# ---------------------------------------------------------------- enc / rec
def enc(v):
    if isinstance(v, bool):
        return v
    if isinstance(v, int):
        return v
    if isinstance(v, float):
        if math.isnan(v):
            return {"$f": "nan"}
        if math.isinf(v):
            return {"$f": "inf" if v > 0 else "-inf"}
        if v == 0.0 and math.copysign(1.0, v) < 0:
            return {"$f": "-0.0"}
        return v
    if isinstance(v, (bytes, bytearray)):
        return {"$b": bytes(v).hex()}
    if isinstance(v, (list, tuple)):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        return {str(k): enc(x) for k, x in v.items()}
    if v is None or isinstance(v, str):
        return v
    raise TypeError("khong ma hoa duoc %r" % (type(v),))


class Rec:
    def __init__(self, fh):
        self.fh = fh
        self.idx = 0

    def add(self, fn, args, out=None, err=None):
        obj = {"fn": fn, "args": [enc(a) for a in args]}
        if err is not None:
            obj["err"] = err
        else:
            obj["out"] = out
        self.fh.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n")
        self.idx += 1


def sha_bytes(b):
    return hashlib.sha256(b).hexdigest()


def img_info(rec, im, fmt=None, quality=None, text=False, lossy=False):
    d = {
        "mode": im.mode,
        "w": im.width,
        "h": im.height,
        "sha256": sha_bytes(im.tobytes()),
    }
    if fmt is not None:
        d["fmt"] = fmt
        if quality is not None:
            d["quality"] = int(quality)
    if text:
        d["text"] = True
    if lossy:
        d["lossy"] = True
    if text or lossy:
        name = "c%04d.png" % rec.idx
        im.save(os.path.join(TARGET, name), format="PNG")
        d["ref"] = name
    return d


# ---------------------------------------------------------------- fake ctrl
class Fake:
    def __init__(self):
        self._render_lock = threading.RLock()
        self._lock = self._render_lock
        self._t0 = 0.0
        self._mb_draft = {
            "mode": 4,
            "mode_index": 0,
            "theme": 0,
            "image_path": "",
            "image_fit": "cover",
            "image_rotate": 0,
        }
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
        self._captured = None
        # Cac phuong thuc controller duoc render_* goi lai (khong khoi dong thiet bi).
        self._render_vga_lcd_pil = types.MethodType(
            AA.AstryxController._render_vga_lcd_pil, self
        )
        self._get_gif_frames = types.MethodType(
            AA.AstryxController._get_gif_frames, self
        )
        self._faith_masks = types.MethodType(AA.AstryxController._faith_masks, self)

    def _encode_img(self, im, fmt="PNG", quality=88):
        self._captured = (im.copy(), fmt, int(quality))
        return AA.AstryxController._encode_img(im, fmt, quality)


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


def rel(p):
    return os.path.relpath(p, ROOT).replace(os.sep, "/")


def build_sources(seed):
    os.makedirs(SRC_DIR, exist_ok=True)
    paths = {}
    specs = [
        ("rgb_land", "RGB", 64, 40, seed * 11 + 1, False),
        ("rgb_port", "RGB", 40, 64, seed * 11 + 2, False),
        ("rgb_sq", "RGB", 48, 48, seed * 11 + 3, False),
        ("rgba_land", "RGBA", 64, 40, seed * 11 + 4, True),
        ("rgba_port", "RGBA", 40, 64, seed * 11 + 5, True),
        ("l_gray", "L", 50, 30, seed * 11 + 6, False),
        ("big_land", "RGB", 900, 700, seed * 11 + 7, False),
        ("tall", "RGB", 120, 400, seed * 11 + 8, False),
    ]
    for name, mode, w, h, sd, ap in specs:
        im = make_img(mode, w, h, sd, ap)
        p = os.path.join(SRC_DIR, name + ".png")
        im.save(p, format="PNG")
        paths[name] = rel(p)
    # Palette PNG (P, co transparency)
    pim = make_img("RGBA", 56, 36, seed * 11 + 9, True).convert("P", palette=Image.Palette.ADAPTIVE)
    pp = os.path.join(SRC_DIR, "p_pal.png")
    pim.save(pp, format="PNG")
    paths["p_pal"] = rel(pp)
    # JPEG + EXIF orientation 1..8
    base = make_img("RGB", 48, 32, seed * 11 + 20, False)
    for o in range(1, 9):
        ex = Image.Exif()
        ex[0x0112] = o
        p = os.path.join(SRC_DIR, "exif_%d.jpg" % o)
        base.save(p, format="JPEG", quality=90, subsampling=2, exif=ex)
        paths["exif_%d" % o] = rel(p)
    # WebP (lossy)
    wp = os.path.join(SRC_DIR, "img.webp")
    make_img("RGB", 64, 40, seed * 11 + 21, False).save(wp, format="WEBP", quality=80)
    paths["webp"] = rel(wp)
    # JPEG thuong
    jp = os.path.join(SRC_DIR, "img.jpg")
    make_img("RGB", 64, 40, seed * 11 + 22, False).save(jp, format="JPEG", quality=88, subsampling=2)
    paths["jpg"] = rel(jp)
    # Tep hong / rong
    with open(os.path.join(ROOT, CORRUPT), "wb") as f:
        f.write(b"day khong phai anh")
    with open(os.path.join(ROOT, CORRUPT_GIF), "wb") as f:
        f.write(b"GIF89a hong")
    with open(os.path.join(ROOT, EMPTY), "wb") as f:
        f.write(b"")
    return paths


# ---------------------------------------------------------------- helpers run
SRC_LOSSY = {"jpg", "webp"}


def is_lossy_path(path):
    ext = os.path.splitext(path)[1].lower()
    return ext in (".jpg", ".jpeg", ".webp")


def run_img(rec, fn, args, make, text=False, lossy=False):
    try:
        im = make()
    except Exception as e:  # noqa: BLE001
        rec.add(fn, args, err=type(e).__name__)
    else:
        rec.add(fn, args, out=img_info(rec, im, text=text, lossy=lossy))


def run_enc(rec, fake, fn, args, call, text=False, lossy=False):
    fake._captured = None
    try:
        ret = call()
    except Exception as e:  # noqa: BLE001
        rec.add(fn, args, err=type(e).__name__)
        return
    if fake._captured is None:
        # Cache thumbnail: ham tra (bytes, mime). PNG giai lai duoc dung diem anh.
        if isinstance(ret, tuple) and len(ret) == 2 and isinstance(ret[0], (bytes, bytearray)):
            data, mime = ret
            if mime == "image/png":
                im = Image.open(io.BytesIO(bytes(data)))
                im.load()
                fake._captured = (im.copy(), "PNG", 0)
            else:
                rec.add(fn, args, err="RuntimeError")
                return
        else:
            rec.add(fn, args, err="RuntimeError")
            return
    im, fmt, q = fake._captured
    if fmt == "JPEG":
        out = img_info(rec, im, fmt="jpeg", quality=q, text=text, lossy=lossy)
    else:
        out = img_info(rec, im, fmt="png", text=text, lossy=lossy)
    rec.add(fn, args, out=out)


def set_draft(fake, d):
    fake._mb_draft = dict(d)


def set_elapsed(fake, elapsed):
    # Giu phep tru 1000.0 - (1000.0 - elapsed) khong lam lech so thuc.
    fake._t0 = 0.0
    AA.time.now = float(elapsed)


def make_rows(rows):
    return [[str(a), str(b)] for a, b in rows]


# ---------------------------------------------------------------- cases
def add_sources_import(rec, fake, src, seed):
    # ---------------------------------------------------------- prepare_image
    exact_sources = ["rgb_land", "rgb_port", "rgb_sq", "rgba_land", "p_pal"]
    fits = ["cover", "fit", "stretch", "bogus"]
    rotates = [0, 90, 180, 270, 30, -30, 45, 13]
    for sn in exact_sources:
        p = src[sn]
        for fit in fits:
            for rot in rotates:
                args = [p, fit, rot, 288, 512]
                run_img(
                    rec,
                    "preview.prepare_image",
                    args,
                    lambda p=p, fit=fit, rot=rot: RL.prepare_image(
                        Image.open(p), fit, rot, 288, 512
                    ),
                )
    # Kich thuoc lon (720x1280) cho vai to hop
    for fit in fits:
        for rot in [0, 90, 30, 180]:
            args = [src["rgb_land"], fit, rot, 720, 1280]
            run_img(
                rec,
                "preview.prepare_image",
                args,
                lambda fit=fit, rot=rot: RL.prepare_image(
                    Image.open(src["rgb_land"]), fit, rot, 720, 1280
                ),
            )
    # Nguon JPEG/WebP/EXIF/L
    lossy_sources = ["exif_%d" % o for o in range(1, 9)] + ["webp", "jpg", "l_gray"]
    for sn in lossy_sources:
        p = src[sn]
        lossy = is_lossy_path(p)
        for fit in ["cover", "fit"]:
            for rot in [0, 90, 30]:
                args = [p, fit, rot, 288, 512]
                run_img(
                    rec,
                    "preview.prepare_image",
                    args,
                    lambda p=p, fit=fit, rot=rot: RL.prepare_image(
                        Image.open(p), fit, rot, 288, 512
                    ),
                    lossy=lossy,
                )
    # Nguon loi
    for p in [MISSING, CORRUPT, EMPTY]:
        args = [p, "cover", 0, 288, 512]
        run_img(
            rec,
            "preview.prepare_image",
            args,
            lambda p=p: RL.prepare_image(Image.open(p), "cover", 0, 288, 512),
        )

    # ---------------------------------------------------------- fit_image
    fit_sources = ["rgb_land", "rgb_port", "rgba_land", "rgba_port", "p_pal",
                   "exif_6", "webp", "jpg", "l_gray"]
    for sn in fit_sources:
        p = src[sn]
        lossy = is_lossy_path(p)
        for fit in fits:
            args = [p, fit, [0, 0, 0]]
            run_img(
                rec,
                "preview.fit_image",
                args,
                lambda p=p, fit=fit: G.fit_image(Image.open(p), fit, (0, 0, 0)),
                lossy=lossy,
            )
    # bg khac
    for fit in ["fit", "stretch", "cover"]:
        args = [src["rgba_land"], fit, [10, 20, 30]]
        run_img(
            rec,
            "preview.fit_image",
            args,
            lambda fit=fit: G.fit_image(Image.open(src["rgba_land"]), fit, (10, 20, 30)),
        )
    # fit_image loi
    args = [CORRUPT, "cover", [0, 0, 0]]
    run_img(
        rec,
        "preview.fit_image",
        args,
        lambda: G.fit_image(Image.open(CORRUPT), "cover", (0, 0, 0)),
    )

    # ---------------------------------------------------------- image_to_le565
    for sn in ["rgb_land", "rgba_land", "l_gray", "rgb_sq"]:
        p = src[sn]
        args = [p]
        try:
            b = G.image_to_le565(Image.open(p))
        except Exception as e:  # noqa: BLE001
            rec.add("preview.image_to_le565", args, err=type(e).__name__)
        else:
            rec.add(
                "preview.image_to_le565",
                args,
                out={"len": len(b), "sha256": sha_bytes(b)},
            )

    # ---------------------------------------------------------- render_lcd_text
    texts = ["ROG", "ROG|5090", "Tiếng Việt", "25°C\n99%", "", "AORUS"]
    for i, t in enumerate(texts):
        size = [40, 24, 48, 32, 40, 64][i]
        fg = [(255, 255, 255), (255, 0, 80), (20, 200, 120), (200, 200, 200),
              (255, 255, 255), (10, 10, 10)][i]
        bg = [(0, 0, 0), (10, 10, 10), (0, 0, 0), (255, 255, 255), (0, 0, 0),
              (240, 240, 240)][i]
        args = [t, size, list(fg), list(bg)]
        run_img(
            rec,
            "preview.render_lcd_text",
            args,
            lambda t=t, size=size, fg=fg, bg=bg: G.render_text(t, size, fg, bg),
            text=True,
        )

    # ---------------------------------------------------------- vga_demo
    # paint
    for n in (1, 2, 3):
        for style in [None, VD.FAITH_STYLES and "ICE – xanh băng", "Tối – logo trắng"]:
            args = [n, style]
            def _paint(n=n, style=style):
                full = Image.eval(
                    Image.open(os.path.join(VD.ASSETS, "faith%d.png" % n)).convert("L"),
                    lambda v: 255 - v,
                )
                return VD.paint(full, style)
            run_img(rec, "preview.vga_paint", args, _paint)
    # mode_thumb
    styles = [VD.DEFAULT_STYLE, "ICE – xanh băng", "Tối – logo trắng"]
    for m in range(8):
        if m <= 2:
            for st in styles:
                args = [m, st]
                run_img(
                    rec,
                    "preview.vga_mode_thumb",
                    args,
                    lambda m=m, st=st: VD.mode_thumb(m, st),
                )
        else:
            args = [m, VD.DEFAULT_STYLE]
            run_img(
                rec,
                "preview.vga_mode_thumb",
                args,
                lambda m=m: VD.mode_thumb(m, VD.DEFAULT_STYLE),
            )
    # rainbow_text
    for i, (t, size, phase) in enumerate(
        [("ROG", 40, 0.0), ("AORUS", 32, 0.25), ("Tiếng Việt", 24, 0.5),
         ("25°C\n99%", 20, 0.125)]
    ):
        args = [t, size, phase]
        def _rain(t=t, size=size, phase=phase):
            m = G.render_text(t, size, fg=(255, 255, 255)).convert("L")
            return VD.rainbow_text(m, phase)
        run_img(rec, "preview.vga_rainbow_text", args, _rain, text=True)


def add_ui_early(rec, fake, src):
    # save_thumb som de cac ca sau co anh nguoi dung (test cung chay theo thu tu)
    saves = [
        ("slot", 5, src["rgb_land"], False),
        ("slot", 6, src["rgb_port"], False),
        ("wall", 2, src["rgba_land"], False),
        ("anim", 1, src["big_land"], False),
        ("slot", 7, src["jpg"], True),
    ]
    for kind, idx, p, lossy in saves:
        args = [kind, idx, p]
        try:
            UX.save_thumb(kind, idx, Image.open(p))
            im = Image.open(UX.thumb_file(kind, idx))
        except Exception as e:  # noqa: BLE001
            rec.add("preview.ui_save_thumb", args, err=type(e).__name__)
            continue
        d = img_info(rec, im, text=False, lossy=lossy)
        d["file"] = "%s_%d.png" % (kind, idx)
        rec.add("preview.ui_save_thumb", args, out=d)
    # used_slots / has_custom sau khi luu
    rec.add("preview.ui_used_slots", [], out=UX.used_slots())
    for kind, idx in [("slot", 5), ("slot", 7), ("slot", 9), ("wall", 2)]:
        rec.add("preview.ui_has_custom", [kind, idx], out=bool(UX.has_custom(kind, idx)))


def add_ui_cases(rec, fake, src):
    # placeholder
    for kind, idx, w, h in [
        ("wall", 0, 72, 128), ("anim", 1, 144, 256), ("slot", -1, 72, 128),
        ("wall", 7, 100, 180), ("anim", 3, 72, 128), ("slot", 0, 72, 128),
    ]:
        args = [kind, idx, w, h]
        run_img(
            rec,
            "preview.ui_placeholder",
            args,
            lambda kind=kind, idx=idx, w=w, h=h: UX.placeholder(kind, idx, w, h),
            text=True,
        )
    # hw_background_hd
    for theme in range(6):
        args = [theme]
        run_img(
            rec,
            "preview.ui_hw_background_hd",
            args,
            lambda theme=theme: UX.hw_background_hd(theme),
            lossy=True,
        )
    # hw_theme_thumb
    for theme in range(5):
        args = [theme, 144, 256]
        run_img(
            rec,
            "preview.ui_hw_theme_thumb",
            args,
            lambda theme=theme: UX.hw_theme_thumb(theme, 144, 256),
        )
    # draw_stats / render_demo
    rowsets = [
        [],
        [("CPU", "54C")],
        [("CPU", "54C"), ("GPU", "61C")],
        [("CPU", "61.7C"), ("GPU", "59.4C"), ("VRAM", "19.5C")],
        [("CPU", "61C"), ("GPU", "59C"), ("RAM", "42C"), ("SSD", "38C"), ("FAN", "1200")],
        [("", ""), ("CPU", ""), ("", "5")],
        [("Tiếng Việt", "99.9%"), ("", "")],
    ]
    for theme in range(4):
        for ri, rows in enumerate(rowsets):
            if theme == 3 and ri > 4:
                continue
            r = make_rows(rows)
            args = [theme, r]
            def _draw(theme=theme, rows=rows):
                base = UX.hw_background_hd(theme)
                return UX.draw_stats(base, rows, theme)
            run_img(rec, "preview.ui_draw_stats", args, _draw, text=True)
    for theme in range(4):
        rows = rowsets[(theme + 2) % len(rowsets)]
        r = make_rows(rows)
        for (w, h) in [(288, 512), (240, 400)]:
            args = [theme, r, w, h]
            run_img(
                rec,
                "preview.ui_render_demo",
                args,
                lambda theme=theme, rows=rows, w=w, h=h: UX.render_demo(
                    theme, rows, (w, h)
                ),
                text=True,
            )
    # get_thumb
    gt = [
        ("wall", 0, False), ("wall", 1, False), ("wall", 2, False),
        ("anim", 0, False), ("anim", 1, False), ("anim", 9, True),
        ("slot", 5, False), ("slot", 6, False), ("slot", 9, True),
    ]
    for kind, idx, text in gt:
        args = [kind, idx, 144, 256]
        run_img(
            rec,
            "preview.ui_get_thumb",
            args,
            lambda kind=kind, idx=idx: UX.get_thumb(kind, idx, 144, 256),
            text=text,
            lossy=(kind == "wall" and idx in (0, 1)),
        )
    # used_slots lan nua
    rec.add("preview.ui_used_slots", [], out=UX.used_slots())


def add_controller_mb(rec, fake, src):
    # reset draft mac dinh
    base_draft = {
        "mode": 4, "mode_index": 0, "theme": 0, "image_path": "",
        "image_fit": "cover", "image_rotate": 0,
    }

    # render_mb_thumb
    cases = [
        ("hw", 0, False, False), ("hw", 1, False, False),
        ("hw", 2, False, False), ("hw", 3, False, False),
        ("hw", 4, False, False), ("wall", 0, False, True),
        ("wall", 1, False, True), ("wall", 2, False, False),
        ("anim", 0, False, False), ("anim", 1, False, False),
        ("anim", 5, True, False), ("slot", 5, False, False),
        ("slot", 6, False, False), ("slot", 9, True, False),
        ("wall", 99, True, False),
    ]
    for kind, idx, text, lossy in cases:
        args = [kind, idx]
        run_enc(
            rec,
            fake,
            "preview.render_mb_thumb",
            args,
            lambda kind=kind, idx=idx: AA.AstryxController.render_mb_thumb(fake, kind, idx),
            text=text,
            lossy=lossy,
        )

    # render_mb_lcd: OFF
    for i, d in enumerate([
        dict(base_draft, mode=0),
        dict(base_draft, mode=0, theme=3, mode_index=2),
    ]):
        set_draft(fake, d)
        args = [None, None, None, d, [], None, None, 0.0]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
        )

    # HWMON
    content_rowsets = [
        [],
        [("CPU", "54C")],
        [("CPU", "61.7C"), ("GPU", "59.4C")],
        [("CPU", "61C"), ("GPU", "59C"), ("RAM", "42C")],
        [("CPU", "61C"), ("GPU", "59C"), ("RAM", "42C"), ("SSD", "38C"), ("FAN", "1200")],
        [("CPU", "61C"), ("GPU", "59C"), ("RAM", "42C"), ("SSD", "38C"), ("FAN", "1200"), ("PUMP", "3000")],
        [("", ""), ("CPU", "")],
    ]
    hm_cases = []
    for theme in range(6):
        hm_cases.append((theme, 0, None, None))
        hm_cases.append((theme, 1, 54.5, 42.25))
        hm_cases.append((theme, 2, None, None))
    for i, rows in enumerate(content_rowsets):
        hm_cases.append((i % 4, i + 1, None, None, rows))
    for c in hm_cases:
        theme, ri, ct, rt = c[:4]
        rows = c[4] if len(c) > 4 else []
        d = dict(base_draft, mode=4, theme=theme)
        set_draft(fake, d)
        fake._mb_rows = list(rows)
        fake._cpu_temp = ct
        fake._ram_temp = rt
        rr = make_rows(rows)
        args = [None, None, None, d, rr, ct, rt, 0.0]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
            text=True,
        )

    # WALLPAPER
    for idx in [0, 1, 2, 3, 4, 5, 99]:
        d = dict(base_draft, mode=1, mode_index=idx)
        set_draft(fake, d)
        args = [None, None, None, d, [], None, None, 0.0]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
            text=(idx == 99),
            lossy=(idx != 99),
        )

    # ANIM
    for idx, elapsed in [(0, 0.0), (0, 0.125), (0, 0.3), (0, 1.0),
                         (1, 0.2), (1, 0.9), (2, 0.0), (99, 0.5)]:
        d = dict(base_draft, mode=3, mode_index=idx)
        set_draft(fake, d)
        set_elapsed(fake, elapsed)
        args = [None, None, None, d, [], None, None, elapsed]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
            text=(idx >= 2),
        )

    # SLOT
    slot_cases = [
        # (idx, image_path, fit, rotate, text, lossy)
        (0, src["rgb_land"], "cover", 0, False, False),
        (0, src["rgb_port"], "fit", 90, False, False),
        (0, src["rgba_land"], "stretch", 30, False, False),
        (0, src["exif_6"], "cover", 0, False, True),
        (0, src["webp"], "fit", 0, False, True),
        (0, src["jpg"], "bogus", 180, False, True),
        (0, MISSING, "cover", 0, True, False),
        (0, CORRUPT, "cover", 0, True, False),
        (5, src["rgb_land"], "cover", 0, False, False),
        (6, src["rgb_port"], "fit", 90, False, False),
        (9, src["rgb_land"], "cover", 0, True, False),
    ]
    for idx, ip, fit, rot, text, lossy in slot_cases:
        d = dict(base_draft, mode=2, mode_index=idx, image_path=ip,
                 image_fit=fit, image_rotate=rot)
        set_draft(fake, d)
        args = [None, None, None, d, [], None, None, 0.0]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
            text=text,
            lossy=lossy,
        )

    # mode la
    for m in [5, 8, -1]:
        d = dict(base_draft, mode=m)
        set_draft(fake, d)
        args = [None, None, None, d, [], None, None, 0.0]
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda: AA.AstryxController.render_mb_lcd(fake),
        )

    # override mode/idx/theme
    for mode_arg, idx_arg, theme_arg in [(0, 0, 0), (1, 2, 0), (4, 0, 2), (2, 5, 0)]:
        d = dict(base_draft, mode=4, mode_index=0, theme=0, image_path=src["rgb_land"])
        set_draft(fake, d)
        fake._mb_rows = []
        fake._cpu_temp = None
        fake._ram_temp = None
        set_elapsed(fake, 0.0)
        args = [mode_arg, idx_arg, theme_arg, d, [], None, None, 0.0]
        text = mode_arg in (4, 2) and (mode_arg != 2 or idx_arg not in (5, 6))
        run_enc(
            rec, fake, "preview.render_mb_lcd", args,
            lambda mode_arg=mode_arg, idx_arg=idx_arg, theme_arg=theme_arg:
                AA.AstryxController.render_mb_lcd(fake, mode_arg, idx_arg, theme_arg),
            text=text,
            lossy=(mode_arg == 1),
        )

    # render_mb_image_preview
    for p, fit, rot, text, lossy in [
        (src["rgb_land"], "cover", 0, False, False),
        (src["rgb_port"], "fit", 90, False, False),
        (src["rgba_land"], "stretch", 30, False, False),
        (src["exif_6"], "cover", 0, False, True),
        (src["webp"], "fit", 0, False, True),
        (src["jpg"], "cover", 180, False, True),
        (MISSING, "cover", 0, False, False),
        (CORRUPT, "cover", 0, False, False),
        ("", "cover", 0, False, False),
    ]:
        args = [p, fit, rot]
        run_enc(
            rec, fake, "preview.render_mb_image_preview", args,
            lambda p=p, fit=fit, rot=rot:
                AA.AstryxController.render_mb_image_preview(fake, p, fit, rot),
            text=text,
            lossy=lossy,
        )


def add_controller_vga(rec, fake, src):
    # render_vga_thumb
    for m in [0, 1, 2, 3, 4, 5, 6, 7, 7, 99, -3]:
        args = [m]
        run_enc(
            rec, fake, "preview.render_vga_thumb", args,
            lambda m=m: AA.AstryxController.render_vga_thumb(fake, m),
        )
    # gif_frames truc tiep
    cases = [
        ("custom", "k-mb", SRC_ANIM, 288, 512, "cover", 24),
        ("custom", "k-mb2", SRC_ANIM, 288, 512, "fit", 5),
        ("custom", "k-vga", SRC_PET, 320, 170, "cover", 24),
        ("custom", "k-0", SRC_ANIM, 0, 0, "cover", 24),
        ("custom", "k-miss", MISSING, 320, 170, "cover", 24),
        ("custom", "k-bad", CORRUPT_GIF, 320, 170, "cover", 24),
        ("custom", "k-png", src["rgb_land"], 320, 170, "cover", 24),
    ]
    for kind, keyarg, path, w, h, fit, maxf in cases:
        if kind == "custom":
            key = ("custom", keyarg)
        else:
            key = (kind,)
        size = (w, h) if w and h else None
        args = [kind, keyarg, path, w, h, fit, maxf]
        try:
            frames = AA.AstryxController._get_gif_frames(
                fake, key, path, size=size, fit=fit, max_f=maxf
            )
        except Exception as e:  # noqa: BLE001
            rec.add("preview.gif_frames", args, err=type(e).__name__)
            continue
        out = {
            "frames": [
                {"mode": f.mode, "w": f.width, "h": f.height,
                 "sha256": sha_bytes(f.tobytes())}
                for f in frames
            ]
        }
        rec.add("preview.gif_frames", args, out=out)

    # render_vga_lcd
    sample1 = {"temp": 61.7, "clk": 2715.0, "use": 98.4, "fan": 1450.0,
               "mclk": 11201.0, "mu": 12.3, "pw": 240.0}
    sample2 = {"temp": 0.0, "clk": 0.0, "use": 0.0, "fan": 0.0,
               "mclk": 0.0, "mu": 0.0, "pw": 0.0}
    sample_none = {"temp": None}
    base_gpu = {}
    vga_cases = []
    # off
    vga_cases.append((None, base_gpu, sample1, False, None, 0.0, False, False))
    # 0..2 ten modes
    masks = [0, 0x01, 0x80, 0x81, 0xFF, 0x2A]
    for m in range(3):
        for mb in masks:
            for elapsed in [0.0, 3.0, 7.0]:
                g = {"dash_mask": mb, "dash_interval": 3}
                if mb == 0x2A and elapsed != 3.0:
                    continue
                txt = mb != 0
                vga_cases.append((m, g, sample1 if elapsed != 7.0 else sample_none,
                                  True, None, elapsed, txt, False))
        # sample 0
        vga_cases.append((m, {"dash_mask": 0x81}, sample2, True, None, 0.0, True, False))
    # mode 3 image
    for p, fit, lossy in [
        (src["rgb_land"], "cover", False), (src["rgb_port"], "fit", False),
        (src["rgba_land"], "stretch", False), (src["exif_6"], "cover", True),
        (src["webp"], "fit", True), (MISSING, "cover", False),
        (CORRUPT, "cover", False),
    ]:
        g = {"lcd_mode": 3, "image": p, "fit": fit}
        vga_cases.append((3, g, sample1, True, None, 0.0, False, lossy))
    # mode 4 text
    for i, (txt, size, rb, elapsed) in enumerate([
        ("ROG", 40, True, 0.0), ("AORUS", 32, True, 0.25),
        ("Tiếng Việt\n25°C", 24, True, 0.5), ("", 40, True, 0.0),
        ("ROG|5090", 20, False, 0.0), ("ABC", 80, True, 0.125),
        ("Test", 40, False, 0.7), ("Ộ", 40, True, 0.9),
    ]):
        g = {"lcd_mode": 4, "text": txt, "text_size": size, "rainbow": rb}
        vga_cases.append((4, g, sample1, True, None, elapsed, True, False))
    # mode 5 gif
    for p, fit, elapsed in [
        (SRC_ANIM, "cover", 0.0), (SRC_ANIM, "fit", 0.2),
        (SRC_ANIM, "stretch", 0.5), (SRC_PET, "cover", 0.3),
        (SRC_PET, "fit", 0.0), (MISSING, "cover", 0.0),
        (CORRUPT_GIF, "cover", 0.0),
    ]:
        g = {"lcd_mode": 5, "gif": p, "fit": fit}
        vga_cases.append((5, g, sample1, True, None, elapsed, False, False))
    # mode 6 pet
    for elapsed in [0.0, 0.125, 0.5, 1.0]:
        g = {"lcd_mode": 6}
        vga_cases.append((6, g, sample1, True, None, elapsed, False, False))
    # mode 7 carousel
    for car, iv, elapsed, txt in [
        ([0, 3, 5], 5, 0.0, True), ([0, 3, 5], 5, 3.0, True),
        ([0, 3, 5], 5, 6.0, False), ([3, 5], 2, 0.0, False),
        ([3, 5], 2, 2.0, False), ([], 5, 0.0, True),
        ([6], 5, 0.0, False), ([4, 3], 1, 0.0, True),
        ([9, 3], 5, 0.0, False), ([7], 5, 0.0, True),
    ]:
        g = {"lcd_mode": 7, "carousel": car, "carousel_interval": iv}
        vga_cases.append((7, g, sample1, True, None, elapsed, txt, False))
    # override
    for ov, lcd_mode, elapsed, txt, lossy in [
        ("image", 0, 0.0, False, False), ("text", 0, 0.0, True, False),
        ("gif", 0, 0.0, False, False), ("zzz", 9, 0.0, False, False),
        (None, 9, 0.0, False, False), (None, -1, 0.0, False, False),
    ]:
        g = {"lcd_mode": lcd_mode, "image": src["rgb_land"], "text": "ROG",
             "gif": SRC_ANIM}
        vga_cases.append((None, g, sample1, True, ov, elapsed, txt, lossy))

    for mode_arg, gpu, sample, on, ov, elapsed, text, lossy in vga_cases:
        fake.cfg = {"gpu": json.loads(json.dumps(gpu))}
        fake._gpu_sample = dict(sample)
        fake._vga_lcd_on = bool(on)
        fake._vga_draft_override = ov
        set_elapsed(fake, elapsed)
        # deep copy gpu for args (truoc khi _ensure_gpu_cfg sua cfg)
        gpu_arg = json.loads(json.dumps(gpu))
        samp_arg = {k: v for k, v in sample.items()}
        args = [mode_arg, gpu_arg, samp_arg, bool(on), ov, elapsed]
        run_enc(
            rec, fake, "preview.render_vga_lcd", args,
            lambda mode_arg=mode_arg: AA.AstryxController.render_vga_lcd(fake, mode_arg),
            text=text,
            lossy=lossy,
        )

    # render_vga_hero
    for view, sel, width in [
        ("side", "none", 860), ("side", "led3", 320), ("side", "lcd", 1400),
        ("front", "led0", 1000), ("back", "led4", 700), ("other", "none", 500),
        ("side", "none", 200), ("side", "none", 2000), ("back", "none", 320),
    ]:
        args = [view, sel, width]
        run_enc(
            rec, fake, "preview.render_vga_hero", args,
            lambda view=view, sel=sel, width=width:
                AA.AstryxController.render_vga_hero(fake, view, sel, width),
        )


SRC_ANIM = "assets/builtin/anim_0.gif"
SRC_PET = "assets/vga_lcd/pet_ice.gif"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()
    out_path = ns.out
    if not os.path.isabs(out_path):
        out_path = os.path.join(ROOT, out_path)
    # don sach thu muc tam
    shutil.rmtree(TARGET, ignore_errors=True)
    for d in (SRC_DIR, FONT_DIR, APP_DATA, USER_DIR):
        os.makedirs(d, exist_ok=True)
    # font alias (Windows fonts khong co tren Linux)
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
    fake = Fake()
    with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
        rec = Rec(fh)
        add_sources_import(rec, fake, src, ns.seed)
        add_ui_early(rec, fake, src)
        add_controller_mb(rec, fake, src)
        add_ui_cases(rec, fake, src)
        add_controller_vga(rec, fake, src)
    print("ghi %d dong -> %s" % (rec.idx, out_path))


if __name__ == "__main__":
    main()
