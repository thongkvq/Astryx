#!/usr/bin/env python3
"""Ghi mau hanh vi Python cho parity_text: ve chu kieu Pillow + FreeType.

Cach goi: python3 parity/record_text.py --seed N --out parity/text.jsonl

Luc chay tren may co raqm, script ep layout_engine=BASIC (giong Windows
khong co raqm). Khong dung GPOS/GSUB; layout co ban chi doc bang kern.

Moi dong: {"fn": "<ten>", "args": [...], "out": ...} hoac "err": "TenLoi".
Mau getmask/draw_text luu anh PNG (nen) + base64.
"""

from __future__ import annotations

import argparse
import base64
import io
import json
import math
import os
import random
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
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

FONT_NAMES = list(TS.FONT_IDS)
FONT_DIR = os.path.join(ROOT, "turzx", "fonts")

SIZES = [8, 10, 11, 12, 13, 14, 16, 18, 20, 22, 24, 26, 28, 32,
         36, 40, 48, 56, 64, 72, 80, 96, 112, 128, 160]
BBOX_SIZES = [8, 10, 12, 16, 20, 24, 32, 48, 64, 100, 160]
ANCHORS = [None, "lt", "mt", "rt", "ls"]

CATEGORIES = [
    ("empty", ""),
    ("lower", "abc xyz hello"),
    ("digits", "0123456789 42.5"),
    ("degC", "25.4°C -10°C"),
    ("celsius", "℃"),
    ("percent", "99.9% 1%"),
    ("arrows", "↑↓ ←→"),
    ("viet", "Tiếng Việt đủ dấu: Ầ Ễ Ộ Ử ỹ"),
    ("viet_full",
     "ĂÂĐÊÔƠƯ áàảãạ ăằẳẵặ âầẩẫậ đêềểễệ ôồổỗộ ơờởỡợ ưừửữự "
     "íìỉĩị úùủũụ ýỳỷỹỵ"),
    ("missing", "日本語🙂■□"),
    ("spaces", "  dấu cách đầu cuối  "),
    ("long",
     "Chuỗi rất dài để kiểm tra đo đạc bố cục chữ tiếng Việt và số "
     "0123456789 có dấu °C % ↑↓"),
    ("mixed", "Hello 123 °C 50% ↑↓ Tiếng"),
]
SHORT_TEXTS = [
    "a", "Ab", "i", "W", "0123", "25.4°C", "℃", "99%", "↑↓",
    "Tiếng", "Ág", "ặ", " ", "  a", "a ", "  a  ", "🙂", "日本語",
    "Glacial X870E", "ROG Astral 5080",
]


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
    def __init__(self):
        self.lines = []

    def add(self, fn, args, out=None, err=None):
        obj = {"fn": fn, "args": [enc(a) for a in args]}
        if err is not None:
            obj["err"] = err
        else:
            obj["out"] = enc(out)
        self.lines.append(obj)


def font_for(name, size):
    return TS.get_font(name, size)


def png_b64(im):
    if im.width == 0 or im.height == 0:
        return ""
    buf = io.BytesIO()
    im.save(buf, format="PNG", optimize=False, compress_level=9)
    return base64.b64encode(buf.getvalue()).decode("ascii")


def mask_out(font, text, anchor, start, stroke_width=0):
    m, off = font.getmask2(text, anchor=anchor, start=start,
                           stroke_width=stroke_width)
    im = Image.Image()._new(m)
    if im.mode != "L":
        im = im.convert("L")
    return {
        "w": im.width,
        "h": im.height,
        "dx": int(off[0]),
        "dy": int(off[1]),
        "png": png_b64(im),
    }


def make_bg(mode, w, h, seed, idx):
    ch = len(mode)
    raw = bytearray()
    for y in range(h):
        for x in range(w):
            base = ((x // 7) + (y // 5) + idx * 3) & 0xFF
            for c in range(ch):
                if mode == "L":
                    v = (base * 3 + idx * 11 + seed * 5) & 0xFF
                elif mode == "RGB":
                    v = (base * 2 + c * 40 + idx * 7 + seed * 3) & 0xFF
                else:
                    if c == 3:
                        # alpha 0 / 128 / 255 theo vung
                        v = (0, 128, 255)[(x // 7 + y // 5 + idx) % 3]
                    else:
                        v = (base * 2 + c * 53 + idx * 9 + seed * 7) & 0xFF
                raw.append(v)
    return bytes(raw)


def add_fixed(rec, rng, seed):
    # fonts
    rec.add("text.fonts", [], list(TS.fonts()))

    # font_path
    fp_cases = list(FONT_NAMES) + [
        "BeVietnamPro-Regular.ttf",
        "bevietnampro-regular",
        "ChakraPetch-Bold.TTF",
        "Nope",
        "",
        "OFL",
    ]
    for nm in fp_cases:
        p = TS._font_path(nm)
        rec.add("text.font_path", [nm],
                out=(os.path.basename(p) if p else None))

    # load (truc tiep truetype path, co ca loi kich thuoc)
    for nm, size in [("BeVietnamPro-Regular", 32),
                     ("ChakraPetch-Bold", 13),
                     ("ChakraPetch-SemiBold", 160),
                     ("BeVietnamPro-Regular", 0),
                     ("BeVietnamPro-Regular", -5)]:
        p = TS._font_path(nm)
        try:
            f = _ORIG_TRUETYPE(p, size, layout_engine=ImageFont.Layout.BASIC)
        except Exception as e:  # noqa: BLE001
            rec.add("text.load", [nm, size], err=type(e).__name__)
        else:
            rec.add("text.load", [nm, size], out={"metrics": list(f.getmetrics())})

    # get_font (giong turzx_screen, co fallback + clamp size)
    gf_cases = []
    for nm in FONT_NAMES:
        gf_cases.append((nm, 32))
    gf_cases += [
        ("BeVietnamPro-Regular", 0),
        ("BeVietnamPro-Regular", -5),
        ("ChakraPetch-Bold", 1),
        ("Nope", 20),
        (None, 12),
        ("", 18),
        ("BeVietnamPro-Regular.ttf", 24),
        ("bevietnampro-regular", 24),
        ("ChakraPetch-Bold.TTF", 16),
        ("DejaVuSans", 15),
        ("BeVietnamPro-SemiBold", 44),
        ("BeVietnamPro-Bold", 7),
        ("ChakraPetch-SemiBold", 96),
        ("ChakraPetch-Bold", 160),
        ("Nope2", 33),
        ("BeVietnamPro-Regular", 100),
        ("ChakraPetch-Bold", 48),
    ]
    for nm, size in gf_cases:
        f = TS.get_font(nm, size)
        rec.add("text.get_font", [nm, size], out={
            "size": f.size,
            "metrics": list(f.getmetrics()),
            "len": f.getlength("Ág"),
            "bbox": list(f.getbbox("Ág")),
            "bbox_ls": list(f.getbbox("Ág", anchor="ls")),
        })

    # getmetrics + getlength
    for fi, nm in enumerate(FONT_NAMES):
        for si, size in enumerate(SIZES):
            f = font_for(nm, size)
            rec.add("text.getmetrics", [nm, size], out=list(f.getmetrics()))
            if size <= 36:
                name, text = CATEGORIES[(si + fi) % len(CATEGORIES)]
            else:
                text = SHORT_TEXTS[(si * 3 + fi) % len(SHORT_TEXTS)]
            rec.add("text.getlength", [nm, size, text], out=float(f.getlength(text)))

    # getbbox (nhieu anchor app dung)
    for fi, nm in enumerate(FONT_NAMES):
        for si, size in enumerate(BBOX_SIZES):
            f = font_for(nm, size)
            for ai, anchor in enumerate(ANCHORS):
                if size <= 28:
                    text = CATEGORIES[(si * 2 + fi + ai) % len(CATEGORIES)][1]
                else:
                    text = SHORT_TEXTS[(si * 5 + fi * 2 + ai) % len(SHORT_TEXTS)]
                rec.add("text.getbbox", [nm, size, text, anchor],
                        out=list(f.getbbox(text, anchor=anchor)))

    # getmask: phu moi font x moi co, xoay vong mau chu
    for fi, nm in enumerate(FONT_NAMES):
        for si, size in enumerate(SIZES):
            f = font_for(nm, size)
            if size <= 36:
                text = CATEGORIES[(si + fi * 3) % len(CATEGORIES)][1]
            else:
                text = SHORT_TEXTS[(si * 3 + fi) % len(SHORT_TEXTS)]
            anchor = ANCHORS[(si + fi) % len(ANCHORS)]
            start = None
            if (si + fi) % 7 == 3:
                start = (0.5, 0.5)
            elif (si + fi) % 7 == 5:
                start = (0.25, 0.75)
            rec.add("text.getmask", [nm, size, text, anchor, start],
                    out=mask_out(f, text, anchor, start))

    # getmask: anchor/start/chu rong/rong
    for fi, nm in enumerate(FONT_NAMES):
        f = font_for(nm, 32)
        extra = [
            ("Ág", "lt", None),
            ("j", "mt", (0.5, 0.5)),
            ("Tiếng", "rt", (0.25, 0.75)),
            ("25.4°C", "ls", (-0.5, 0.25)),
            ("↑↓", None, (0.1, 0.1)),
            ("", "lt", (0.5, 0.5)),
        ]
        for text, anchor, start in extra:
            rec.add("text.getmask", [nm, 32, text, anchor, start],
                    out=mask_out(f, text, anchor, start))

    # helper _text_bbox / _line_height / _measure_line
    for fi, nm in enumerate(FONT_NAMES):
        for size in [8, 12, 24, 32, 64]:
            f = font_for(nm, size)
            rec.add("text.line_height", [nm, size], out=int(TS._line_height(f)))
            for text in ["Ágỹ", "", "Tiếng Việt", "  A  ", "℃"]:
                rec.add("text.text_bbox", [nm, size, text],
                        out=list(TS._text_bbox(f, text)))
    for fi, nm in enumerate(FONT_NAMES):
        f = font_for(nm, 32)
        for ls in [0, 2.5]:
            for line in ["", "Ag", "Tiếng Việt", "e\u0301a\u0300", "  a  ",
                         "ĂÂĐÊÔƠƯ áàảãạ"]:
                rec.add("text.measure_line", [nm, 32, line, ls],
                        out=float(TS._measure_line(f, line, ls)))

    # fit_font (monkeypatch get_font da ep BASIC o tren)
    fit_cases = []
    fit_texts = [
        "Bài dài cần co trong khung hẹp",
        "Tiếng Việt đủ dấu",
        "Dòng một\nDòng hai\nDòng ba rất dài để xuống cỡ",
        "℃ ↑↓ 99%",
        "",
    ]
    for fi, nm in enumerate(FONT_NAMES):
        for k, text in enumerate(fit_texts):
            fit_cases.append([
                nm, [72, 48, 64, 40, 32][k % 5], text,
                [120, 180, 0, 60, 200][(fi + k) % 5],
                [40, 70, 90, 0, 30][(fi + k) % 5],
                [6, 6, 8, 8, 10][(fi + k) % 5],
                [0, 1.5, 0, -0.5, 2.0][(fi + k) % 5],
            ])
    for _ in range(10):
        nm = rng.choice(FONT_NAMES)
        text = rng.choice([c[1] for c in CATEGORIES] + SHORT_TEXTS)
        fit_cases.append([
            nm,
            rng.choice([16, 24, 32, 48, 64, 96, 160]),
            text,
            rng.choice([0, 40, 80, 150, 240, 400]),
            rng.choice([0, 20, 40, 80, 160]),
            rng.choice([6, 8, 10, 12]),
            rng.choice([0, 0.5, 1.0, 2.0, -1.0]),
        ])
    for args in fit_cases:
        nm, size, text, max_w, max_h, min_size, ls = args
        font, fsize, lines, lh = TS._fit_font(
            nm, size, text, max_w, max_h, min_size=min_size, letter_spacing=ls)
        rec.add("text.fit_font", args, out={
            "size": int(fsize),
            "lines": list(lines),
            "line_h": int(lh),
            "metrics": list(font.getmetrics()),
        })

    # draw_text: L / RGB / RGBA, anchor, toa do le, clip
    draw_cases = [
        ("BeVietnamPro-Regular", 32, "Ág", "lt", 10.5, 8.25, "L", 255, 64, 40),
        ("BeVietnamPro-Regular", 24, "25.4°C", "mt", 30.0, 20.0, "L", 180, 64, 40),
        ("ChakraPetch-Bold", 32, "↑↓ 99%", "rt", 60.0, 10.0, "L", 90, 64, 40),
        ("ChakraPetch-SemiBold", 32, "Tiếng", "ls", 4.5, 30.25, "L", 255, 80, 44),
        ("BeVietnamPro-Bold", 24, "Hello", "lt", 5.5, 6.5, "RGB", [240, 240, 250], 80, 48),
        ("ChakraPetch-Bold", 32, "99%", "rt", 78.0, 20.0, "RGB", [200, 50, 50], 80, 48),
        ("BeVietnamPro-Regular", 32, "℃ ↑↓", "mt", 40.5, 24.5, "RGB", [10, 200, 30], 80, 48),
        ("BeVietnamPro-Regular", 32, "Ag", "lt", 8.0, 8.0, "RGBA", [255, 0, 255, 128], 64, 40),
        ("ChakraPetch-Bold", 32, "℃ ↑↓", "mt", 40.5, 24.5, "RGBA", [10, 200, 30, 200], 80, 48),
        ("BeVietnamPro-SemiBold", 32, "ộ", "ls", -3.5, 12.25, "RGBA", [250, 250, 250, 255], 64, 40),
        ("BeVietnamPro-Regular", 32, "Tiếng Việt", "lt", 70.0, 30.0, "RGBA", [200, 100, 50, 180], 80, 48),
        ("ChakraPetch-SemiBold", 24, "", "lt", 10.0, 10.0, "RGBA", [255, 255, 255, 255], 64, 40),
        ("ChakraPetch-Bold", 48, "A", "lt", 5.0, 5.0, "L", 220, 64, 60),
        ("BeVietnamPro-Regular", 16, "  a ", "rt", 60.25, 39.75, "L", 255, 64, 40),
    ]
    for ci, args in enumerate(draw_cases):
        nm, size, text, anchor, x, y, mode, fill, w, h = args
        bg = Image.frombytes(mode, (w, h), make_bg(mode, w, h, seed, ci))
        bg_png = png_b64(bg)
        im = bg.copy()
        if mode == "RGBA":
            d = ImageDraw.Draw(im, "RGBA")
        else:
            d = ImageDraw.Draw(im)
        fill_py = tuple(fill) if isinstance(fill, list) else fill
        d.text((x, y), text, font=font_for(nm, size), fill=fill_py, anchor=anchor)
        rec.add("text.draw_text", [nm, size, text, anchor, x, y, mode, fill, w, h, bg_png],
                out={"png": png_b64(im)})

    # random extras theo seed (de seed khac ra file khac)
    for _ in range(24):
        nm = rng.choice(FONT_NAMES)
        size = rng.choice([8, 9, 10, 11, 12, 13, 16, 18, 20, 22, 24, 28, 32, 40, 48, 64])
        if size <= 24 and rng.random() < 0.6:
            text = rng.choice(CATEGORIES)[1]
        else:
            text = rng.choice(SHORT_TEXTS)
        anchor = rng.choice(ANCHORS)
        start = None
        if rng.random() < 0.5:
            start = (rng.choice([-0.75, -0.5, -0.25, 0.1, 0.25, 0.4, 0.5, 0.75, 1.25]),
                     rng.choice([-0.75, -0.5, -0.25, 0.1, 0.25, 0.4, 0.5, 0.75, 1.25]))
        f = font_for(nm, size)
        rec.add("text.getmask", [nm, size, text, anchor, start],
                out=mask_out(f, text, anchor, start))

    for _ in range(15):
        nm = rng.choice(FONT_NAMES)
        size = rng.choice(SIZES)
        text = rng.choice(CATEGORIES)[1] if rng.random() < 0.6 else rng.choice(SHORT_TEXTS)
        anchor = rng.choice(ANCHORS)
        f = font_for(nm, size)
        rec.add("text.getbbox", [nm, size, text, anchor],
                out=list(f.getbbox(text, anchor=anchor)))

    for _ in range(15):
        nm = rng.choice(FONT_NAMES)
        size = rng.choice(SIZES)
        text = rng.choice(CATEGORIES)[1] if rng.random() < 0.6 else rng.choice(SHORT_TEXTS)
        f = font_for(nm, size)
        rec.add("text.getlength", [nm, size, text], out=float(f.getlength(text)))
        rec.add("text.getmetrics", [nm, size], out=list(f.getmetrics()))

    for _ in range(10):
        nm = rng.choice(FONT_NAMES)
        text = rng.choice(CATEGORIES)[1] if rng.random() < 0.5 else rng.choice(SHORT_TEXTS)
        ls = rng.choice([0, 0.5, 1.0, 2.0, -0.5])
        f = font_for(nm, 32)
        rec.add("text.measure_line", [nm, 32, text, ls],
                out=float(TS._measure_line(f, text, ls)))

    # Mau stroke (vien) - ghi sau tat ca mau cu, dung rng rieng.
    add_stroke(rec, seed)


def draw_text_on(im, font, text, anchor, x, y, mode, fill, stroke_fill, sw):
    # Ve text (co the co vien) len ban sao cua nen im.
    im = im.copy()
    if mode == "L":
        d = ImageDraw.Draw(im)
    else:
        d = ImageDraw.Draw(im, "RGBA")
    fill_py = tuple(fill) if isinstance(fill, (list, tuple)) else fill
    if stroke_fill is None:
        stroke_py = None
    elif isinstance(stroke_fill, (list, tuple)):
        stroke_py = tuple(stroke_fill)
    else:
        stroke_py = stroke_fill
    d.text((x, y), text, font=font, fill=fill_py, anchor=anchor,
           stroke_width=sw, stroke_fill=stroke_py)
    return png_b64(im)


def add_stroke(rec, seed):
    rng2 = random.Random(seed ^ 0x57AB)
    sizes = [8, 12, 16, 24, 32, 48, 64, 80, 120]
    anchors = ["lm", "mm", "rm", "ls", "lt", "mt", "rt", None]
    texts = ["Tiếng Việt đủ dấu", "Ág", "0123456789", "25.4°C", "99.9%", ""]
    widths = [1, 2, 3, 4, 5, 6]
    starts = [None, (0.5, 0.5), (-0.25, 0.75)]
    mask_texts = ["Ág", "Tiếng", "25.4°C", "99%", "", "H"]

    # getbbox_stroke: moi font x moi co x moi anchor
    for fi, nm in enumerate(FONT_NAMES):
        for si, size in enumerate(sizes):
            f = font_for(nm, size)
            for ai, anchor in enumerate(anchors):
                text = texts[(fi + si + ai) % len(texts)]
                sw = widths[(fi * 3 + si * 2 + ai) % len(widths)]
                rec.add("text.getbbox_stroke",
                        [nm, size, text, anchor, sw],
                        out=list(f.getbbox(text, anchor=anchor,
                                           stroke_width=sw)))

    # getmask_stroke: moi font x moi co, roi them moi anchor o co 24/32
    for fi, nm in enumerate(FONT_NAMES):
        for si, size in enumerate(sizes):
            f = font_for(nm, size)
            text = mask_texts[(fi * 2 + si + 0) % len(mask_texts)]
            anchor = anchors[(fi + si) % len(anchors)]
            start = starts[(fi + si) % len(starts)]
            sw = widths[(fi + si) % len(widths)]
            rec.add("text.getmask_stroke",
                    [nm, size, text, anchor, start, sw],
                    out=mask_out(f, text, anchor, start, stroke_width=sw))
        for size in [24, 32]:
            f = font_for(nm, size)
            for ai, anchor in enumerate(anchors):
                text = mask_texts[(fi * 2 + ai + 2) % len(mask_texts)]
                start = starts[ai % len(starts)]
                sw = widths[(fi + size + ai) % len(widths)]
                rec.add("text.getmask_stroke",
                        [nm, size, text, anchor, start, sw],
                        out=mask_out(f, text, anchor, start,
                                     stroke_width=sw))

    # draw_text_stroke: nen nho <= 96x72, co ca fill va stroke fill
    draw_tpl = [
        (16, "Tiếng", "lm", 2.5, 24.0, "RGB", (240, 240, 250),
         (0, 0, 0, 150), 1, 64, 48),
        (20, "25.4°C", "mm", 32.0, 24.0, "RGB", (200, 50, 50),
         (0, 0, 0, 150), 2, 64, 48),
        (24, "Ág", "rm", 62.25, 24.0, "RGB", (10, 200, 30),
         (0, 0, 0, 150), 3, 64, 48),
        (16, "99.9%", "ls", 4.5, 34.25, "RGB", (255, 255, 255),
         (0, 0, 0, 150), 2, 80, 56),
        (12, "0123", "lt", 3.25, 2.75, "RGB", (250, 220, 40),
         None, 1, 64, 48),
        (16, "", "mm", 30.0, 20.0, "RGB", (255, 255, 255),
         (255, 0, 0, 200), 2, 64, 48),
        (24, "H", "mt", 40.5, 8.5, "RGB", (0, 0, 0),
         (255, 255, 0, 180), 4, 80, 56),
        (16, "Ág", "lt", 2.25, 1.75, "RGBA", (255, 255, 255, 200),
         (0, 0, 0, 150), 2, 48, 40),
        (20, "Tiếng", "rm", 46.5, 20.0, "RGBA", (200, 100, 50, 180),
         None, 1, 48, 40),
        (16, "25.4°C", "lm", 4.5, 24.25, "L", 255, 0, 2, 64, 48),
        (32, "Ág", "mm", 48.0, 36.0, "RGB", (250, 250, 250),
         (0, 0, 0, 150), 5, 96, 72),
        (24, "Tiếng", "ls", 4.5, 30.5, "RGB", (200, 50, 50),
         (0, 0, 0, 150), 6, 64, 48),
        (16, "Ág", "lm", 3.5, 18.25, "L", 200, None, 3, 64, 48),
        (10, "Tiếng Việt đủ dấu", "lt", 2.25, 2.5, "RGB",
         (240, 240, 250), (0, 0, 0, 150), 1, 96, 72),
    ]
    for fi, nm in enumerate(FONT_NAMES):
        for ti, tpl in enumerate(draw_tpl):
            (size, text, anchor, x, y, mode, fill, stroke_fill, sw,
             w, h) = tpl
            idx = 40 + fi * 31 + ti
            # Nen co dinh cho mau stroke (khong phu thuoc --seed) de cung
            # ket qua o moi seed; mau cu phia tren van theo seed.
            bg = Image.frombytes(mode, (w, h),
                                 make_bg(mode, w, h, 1, idx))
            bg_png = png_b64(bg)
            out_png = draw_text_on(bg, font_for(nm, size), text, anchor,
                                   x, y, mode, fill, stroke_fill, sw)
            fill_json = list(fill) if isinstance(fill, tuple) else fill
            sf_json = (list(stroke_fill)
                       if isinstance(stroke_fill, tuple) else stroke_fill)
            rec.add("text.draw_text_stroke",
                    [nm, size, text, anchor, x, y, mode, fill_json,
                     sf_json, sw, w, h, bg_png],
                    out={"png": out_png})


def load_var_font(path, size, bname):
    f = ImageFont.truetype(path, size,
                           layout_engine=ImageFont.Layout.BASIC)
    f.set_variation_by_name(bname)
    return f


def add_varfont(rec, path):
    # Che do font bien doi: chi ghi mau cho mot font, args[0] la path goc.
    try:
        f0 = ImageFont.truetype(path, 32,
                                layout_engine=ImageFont.Layout.BASIC)
        names = list(f0.get_variation_names())
    except Exception as e:  # noqa: BLE001
        rec.add("text.var_names", [path], err=type(e).__name__)
        return
    rec.add("text.var_names", [path],
            out=[n.decode("latin-1") for n in names])

    measure_texts = ["Tiếng Việt đủ dấu", "25.4°C", "99.9%", "Ág",
                     "0123456789", ""]
    mask_sizes = [8, 12, 16, 20, 24, 32, 40, 48, 64, 80, 100, 130]
    mask_texts = ["Ág", "Tiếng", "25.4°C", "99%", "", "H"]
    mask_widths = [0, 1, 2, 3, 5, 6]
    anchors = ["lm", "mm", "rm", "ls"]
    starts = [None, (0.5, 0.5), (-0.25, 0.75)]
    draw_tpl = [
        (16, "Ág", "lm", 4.5, 24.0, "RGB", (240, 240, 250),
         (0, 0, 0, 150), 2, 64, 48),
        (16, "Tiếng", "mm", 32.0, 24.0, "RGB", (200, 50, 50),
         None, 1, 64, 48),
        (20, "25.4°C", "rm", 46.5, 20.0, "RGBA",
         (255, 255, 255, 200), (0, 0, 0, 150), 3, 48, 40),
        (12, "99.9%", "lt", 2.25, 1.75, "RGBA",
         (10, 200, 30, 180), (255, 0, 255, 120), 1, 48, 40),
    ]

    for ni, bname in enumerate(names):
        name = bname.decode("latin-1")
        # var_load: load font moi o co 32, dat variation theo ten
        try:
            f32 = load_var_font(path, 32, bname)
        except Exception as e:  # noqa: BLE001
            rec.add("text.var_load", [path, 32, name],
                    err=type(e).__name__)
            continue
        rec.add("text.var_load", [path, 32, name],
                out={"metrics": list(f32.getmetrics())})

        # do rong/bbox cho moi co 8..130, ca khong vien va co vien
        for size in range(8, 131):
            text = measure_texts[(size + ni) % len(measure_texts)]
            anchor = anchors[(size + ni) % len(anchors)]
            sw = 1 + ((size - 8) % 6)
            try:
                f = load_var_font(path, size, bname)
            except Exception as e:  # noqa: BLE001
                et = type(e).__name__
                rec.add("text.var_getlength", [path, size, name, text],
                        err=et)
                rec.add("text.var_getbbox",
                        [path, size, name, text, anchor, 0], err=et)
                rec.add("text.var_getbbox",
                        [path, size, name, text, anchor, sw], err=et)
                continue
            try:
                rec.add("text.var_getlength",
                        [path, size, name, text],
                        out=float(f.getlength(text)))
            except Exception as e:  # noqa: BLE001
                rec.add("text.var_getlength",
                        [path, size, name, text],
                        err=type(e).__name__)
            for vsw in [0, sw]:
                try:
                    out = list(f.getbbox(text, anchor=anchor,
                                         stroke_width=vsw))
                except Exception as e:  # noqa: BLE001
                    rec.add("text.var_getbbox",
                            [path, size, name, text, anchor, vsw],
                            err=type(e).__name__)
                else:
                    rec.add("text.var_getbbox",
                            [path, size, name, text, anchor, vsw],
                            out=out)

        # mask: vai co tieu bieu, xoay vong text/anchor/start/do vien
        for mi, size in enumerate(mask_sizes):
            text = mask_texts[(mi + ni) % len(mask_texts)]
            anchor = anchors[(mi + ni) % len(anchors)]
            sw = mask_widths[(mi + ni) % len(mask_widths)]
            start = starts[(mi + ni) % len(starts)]
            args = [path, size, name, text, anchor, start, sw]
            try:
                f = load_var_font(path, size, bname)
                out = mask_out(f, text, anchor, start, stroke_width=sw)
            except Exception as e:  # noqa: BLE001
                rec.add("text.var_getmask", args, err=type(e).__name__)
            else:
                rec.add("text.var_getmask", args, out=out)

        # draw: 4 mau moi ten (2 RGB 64x48, 2 RGBA 48x40)
        for di, tpl in enumerate(draw_tpl):
            (size, text, anchor, x, y, mode, fill, stroke_fill, sw,
             w, h) = tpl
            args = [path, size, name, text, anchor, x, y, mode,
                    list(fill) if isinstance(fill, tuple) else fill,
                    (list(stroke_fill)
                     if isinstance(stroke_fill, tuple) else stroke_fill),
                    sw, w, h]
            try:
                font = load_var_font(path, size, bname)
            except Exception as e:  # noqa: BLE001
                rec.add("text.var_draw_text", args, err=type(e).__name__)
                continue
            bg = Image.frombytes(mode, (w, h),
                                 make_bg(mode, w, h, 0, ni * 10 + di))
            bg_png = png_b64(bg)
            try:
                out_png = draw_text_on(bg, font, text, anchor, x, y,
                                       mode, fill, stroke_fill, sw)
            except Exception as e:  # noqa: BLE001
                rec.add("text.var_draw_text", args + [bg_png],
                        err=type(e).__name__)
            else:
                rec.add("text.var_draw_text", args + [bg_png],
                        out={"png": out_png})


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--varfont", default=None)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()
    rec = Rec()
    if ns.varfont is not None:
        add_varfont(rec, ns.varfont)
    else:
        rng = random.Random(ns.seed ^ 0x5A17)
        add_fixed(rec, rng, ns.seed)
    with open(ns.out, "w", encoding="utf-8", newline="\n") as f:
        for obj in rec.lines:
            f.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n")
    print("ghi %d dong -> %s" % (len(rec.lines), ns.out))


if __name__ == "__main__":
    main()
