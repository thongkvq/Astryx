#!/usr/bin/env python3
"""Ghi mau parity cho thu vien anh tuong thich Pillow (parity/pil.jsonl).

Moi dong la mot JSON: {"fn":...,"args":[...],"out":...} hoac
{"fn":...,"args":[...],"err":"<TenLoi>"}. Anh vao mo ta bang descriptor
{"w":..,"h":..,"mode":"L|RGB|RGBA","seed":..} hoac thay "seed" bang
"fill":[...] (tuy chon "spots":[[x,y,[...]],...]). Anh ra mo ta bang
{"mode":..,"size":[w,h],"sha256":..,"pixels":..}, co "pixels" khi dien tich
< 1024 (hoac luon co voi anh lossy), them "lossy":true voi JPEG/WebP lossy.

Chay: python3 parity/record_pil.py --seed 1 --out parity/pil.jsonl
Cung seed + cung ban Pillow cho ra file giong nhau tung byte (khong timestamp).
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps

MODES = ("L", "RGB", "RGBA")
CHANNELS = {"L": 1, "RGB": 3, "RGBA": 4}
RESAMPLE = ("NEAREST", "BOX", "BILINEAR", "BICUBIC", "LANCZOS")
TRANSPOSE_OPS = (
    "FLIP_LEFT_RIGHT",
    "FLIP_TOP_BOTTOM",
    "ROTATE_90",
    "ROTATE_180",
    "ROTATE_270",
    "TRANSPOSE",
    "TRANSVERSE",
)

# Bang mapping orientation EXIF -> phep transposE tuong ung (1 = copy).
# Da kiem chung voi ImageOps.exif_transpose trong verify_exif_mapping().
EXIF_MAP = {
    1: None,
    2: Image.Transpose.FLIP_LEFT_RIGHT,
    3: Image.Transpose.ROTATE_180,
    4: Image.Transpose.FLIP_TOP_BOTTOM,
    5: Image.Transpose.TRANSPOSE,
    6: Image.Transpose.ROTATE_270,
    7: Image.Transpose.TRANSVERSE,
    8: Image.Transpose.ROTATE_90,
}


# ------------------------------------------------------------------ sinh du lieu

class Rng:
    """LCG nho de sinh tham so (seed, kich thuoc, mau); cung seed -> cung day so."""

    def __init__(self, seed: int) -> None:
        self.s = ((seed & 0xFFFFFFFF) ^ 0x9E3779B9) & 0xFFFFFFFF

    def next(self) -> int:
        self.s = (self.s * 1664525 + 1013904223) & 0xFFFFFFFF
        return self.s

    def byte(self) -> int:
        return (self.next() >> 16) & 0xFF


def xorshift_bytes(seed: int, n: int) -> bytes:
    """Generator pixel chuan (phai khop ban Rust)."""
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


def make_lut(n: int, lcg_seed: int) -> list:
    """Bang tra 8 bit dai n sinh bang LCG (khac nhau moi lan goi)."""
    s = lcg_seed & 0xFFFFFFFF
    out = []
    for _ in range(n):
        s = (s * 1664525 + 1013904223) & 0xFFFFFFFF
        out.append((s >> 24) & 0xFF)
    return out


# ------------------------------------------------------------------ descriptor anh

def desc_seed(mode: str, w: int, h: int, seed: int) -> dict:
    return {"w": int(w), "h": int(h), "mode": mode, "seed": int(seed) & 0xFFFFFFFF}


def desc_fill(mode: str, w: int, h: int, fill) -> dict:
    return {"w": int(w), "h": int(h), "mode": mode, "fill": [int(v) for v in fill]}


def desc_spots(mode: str, w: int, h: int, fill, spots) -> dict:
    d = desc_fill(mode, w, h, fill)
    d["spots"] = [[int(x), int(y), [int(v) for v in vals]] for x, y, vals in spots]
    return d


def build(desc: dict) -> Image.Image:
    """Dung anh Pillow tu descriptor vao (dung chung chuan voi Rust)."""
    assert isinstance(desc, dict), f"descriptor phai la dict: {desc!r}"
    mode = desc["mode"]
    w = desc["w"]
    h = desc["h"]
    assert mode in CHANNELS, f"mode khong hop le: {mode!r}"
    assert isinstance(w, int) and isinstance(h, int) and w >= 0 and h >= 0
    ch = CHANNELS[mode]
    if w == 0 or h == 0:
        return Image.new(mode, (w, h), 0)
    if "seed" in desc:
        assert "fill" not in desc
        data = bytearray(xorshift_bytes(int(desc["seed"]), w * h * ch))
    elif "fill" in desc:
        fill = desc["fill"]
        assert isinstance(fill, list) and len(fill) == ch
        assert all(isinstance(v, int) and 0 <= v <= 255 for v in fill)
        data = bytearray(bytes(fill) * (w * h))
    else:
        raise AssertionError(f"descriptor thieu seed/fill: {desc!r}")
    for spot in desc.get("spots", []):
        assert isinstance(spot, list) and len(spot) == 3
        x, y, val = spot
        assert isinstance(x, int) and isinstance(y, int)
        assert isinstance(val, list) and len(val) == ch
        assert all(isinstance(v, int) and 0 <= v <= 255 for v in val)
        if 0 <= x < w and 0 <= y < h:
            off = (y * w + x) * ch
            data[off:off + ch] = bytes(val)
    return Image.frombytes(mode, (w, h), bytes(data))


def img_desc(im: Image.Image, lossy: bool = False) -> dict:
    """Mo ta anh ra: mode, size, sha256, (lossy), (pixels)."""
    raw = im.tobytes()
    d = {
        "mode": im.mode,
        "size": [im.width, im.height],
        "sha256": hashlib.sha256(raw).hexdigest(),
    }
    if lossy:
        d["lossy"] = True
    if lossy or im.width * im.height < 1024:
        d["pixels"] = raw.hex()
    return d


def save_bytes(im: Image.Image, fmt: str, **kwargs) -> bytes:
    buf = io.BytesIO()
    im.save(buf, fmt, **kwargs)
    return buf.getvalue()


# ------------------------------------------------------------------ cac phep toan

def paste_op(dst_desc, src, box, mask_desc):
    def run():
        dst = build(dst_desc)
        if isinstance(src, dict):
            src_val = build(src)
        elif len(src) == 1:
            src_val = int(src[0])
        else:
            src_val = tuple(src)
        mask = build(mask_desc) if mask_desc is not None else None
        dst.paste(src_val, tuple(box) if box is not None else None, mask)
        return img_desc(dst)
    return run


def alpha_composite_op(dst_desc, src_desc, dest):
    def run():
        dst = build(dst_desc)
        src = build(src_desc)
        dst.alpha_composite(src, tuple(dest) if dest is not None else (0, 0))
        return img_desc(dst)
    return run


def composite_op(d1, d2, dm):
    def run():
        return img_desc(Image.composite(build(d1), build(d2), build(dm)))
    return run


def split_op(d):
    def run():
        return [img_desc(b) for b in build(d).split()]
    return run


def merge_op(mode, bands):
    def run():
        return img_desc(Image.merge(mode, [build(b) for b in bands]))
    return run


def putalpha_op(d, alpha):
    def run():
        im = build(d)
        a = build(alpha) if isinstance(alpha, dict) else alpha
        im.putalpha(a)
        return img_desc(im)
    return run


def point_op(d, lut):
    def run():
        return img_desc(build(d).point(lut))
    return run


def eval_op(d, table):
    def run():
        return img_desc(Image.eval(build(d), lambda v, table=table: table[v]))
    return run


def getbbox_op(d):
    def run():
        bb = build(d).getbbox()
        return list(bb) if bb is not None else None
    return run


def transpose_op(d, op):
    def run():
        return img_desc(build(d).transpose(getattr(Image.Transpose, op)))
    return run


def resize_op(d, ow, oh, fname):
    def run():
        return img_desc(build(d).resize((ow, oh), getattr(Image.Resampling, fname)))
    return run


def resize_box_op(d, ow, oh, fname, box):
    def run():
        im = build(d).resize((ow, oh), getattr(Image.Resampling, fname), box=tuple(box))
        return img_desc(im)
    return run


def fit_op(d, size, method, centering):
    def run():
        im = ImageOps.fit(
            build(d),
            tuple(size),
            method=getattr(Image.Resampling, method),
            bleed=0.0,
            centering=tuple(centering),
        )
        return img_desc(im)
    return run


def contain_op(d, size, method):
    def run():
        im = ImageOps.contain(build(d), tuple(size), method=getattr(Image.Resampling, method))
        return img_desc(im)
    return run


def autocontrast_op(d, cutoff):
    def run():
        return img_desc(ImageOps.autocontrast(build(d), cutoff=cutoff))
    return run


def apply_exif_transpose(im: Image.Image, orientation: int) -> Image.Image:
    op = EXIF_MAP[orientation]
    if op is None:
        return im.copy()
    return im.transpose(op)


def encode_png_op(d):
    def run():
        im = build(d)
        data = save_bytes(im, "PNG")
        dec = Image.open(io.BytesIO(data))
        dec.load()
        assert dec.mode == im.mode and dec.size == im.size
        assert dec.tobytes() == im.tobytes(), "PNG giai ma lai khong khop"
        return img_desc(dec)
    return run


def encode_jpeg_op(d, quality):
    def run():
        im = build(d)
        data = save_bytes(im, "JPEG", quality=quality)
        dec = Image.open(io.BytesIO(data))
        dec.load()
        assert dec.mode == im.mode, f"mode JPEG {dec.mode} != {im.mode}"
        return img_desc(dec, lossy=True)
    return run


# ------------------------------------------------------------------ decode

def decode_out(data: bytes, lossy: bool = False) -> dict:
    """Giai ma anh roi dua ve mode chuan (P -> RGB/RGBA, GIF -> RGBA)."""
    im = Image.open(io.BytesIO(data))
    im.load()
    if im.mode == "P":
        out_mode = "RGBA" if "transparency" in im.info else "RGB"
    elif im.mode in ("L", "RGB", "RGBA"):
        out_mode = im.mode
    else:
        raise AssertionError(f"mode anh khong duoc ho tro trong mau: {im.mode}")
    if im.format == "GIF":
        out_mode = "RGBA"
    out = im.convert(out_mode)
    return img_desc(out, lossy=lossy)


def exif_jpeg(desc: dict, orientation) -> bytes:
    im = build(desc)
    buf = io.BytesIO()
    if orientation is None:
        im.save(buf, "JPEG", quality=90)
    else:
        exif = Image.Exif()
        exif[0x0112] = int(orientation)
        im.save(buf, "JPEG", quality=90, exif=exif.tobytes())
    return buf.getvalue()


def decode_exif_out(data: bytes) -> dict:
    im = Image.open(io.BytesIO(data))
    im.load()
    assert im.mode == "RGB", f"mode JPEG la {im.mode}"
    orientation = im.getexif().get(0x0112)
    return {"image": img_desc(im, lossy=True), "orientation": orientation}


def make_gif_bytes(frames, duration=None, **kwargs) -> bytes:
    buf = io.BytesIO()
    args = {"save_all": True, "append_images": list(frames[1:]), "loop": 0}
    if duration is not None:
        args["duration"] = duration
    args.update(kwargs)
    frames[0].save(buf, "GIF", **args)
    return buf.getvalue()


def gif_frames_out(data: bytes) -> dict:
    im = Image.open(io.BytesIO(data))
    frames = []
    for i in range(im.n_frames):
        im.seek(i)
        frame = im.convert("RGBA")
        frames.append({
            "image": img_desc(frame),
            "duration_ms": int(im.info.get("duration", 0)),
        })
    return {"frames": frames}


def make_p_frames():
    """3 khung P co palette: index 0 trong suot, 1 do, 2 xanh la, 3 xanh duong."""
    palette = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]

    def pf(pixels):
        im = Image.new("P", (6, 6), 0)
        im.putpalette(palette)
        for (x, y), idx in pixels.items():
            im.putpixel((x, y), idx)
        return im

    return [
        pf({(1, 1): 1, (2, 1): 1, (1, 2): 1, (2, 2): 1}),
        pf({(3, 3): 2, (4, 3): 2, (3, 4): 2, (4, 4): 2}),
        pf({(0, 0): 3, (1, 0): 3, (0, 1): 3, (1, 1): 3}),
    ]


# ------------------------------------------------------------------ exif verify

def verify_exif_mapping() -> None:
    """Doi chieu bang EXIF_MAP voi ImageOps.exif_transpose tren JPEG co EXIF."""
    src = Image.frombytes("RGB", (6, 4), xorshift_bytes(12345, 6 * 4 * 3))
    for orientation in range(1, 9):
        exif = Image.Exif()
        exif[0x0112] = orientation
        buf = io.BytesIO()
        src.save(buf, "JPEG", quality=95, exif=exif.tobytes())
        dec = Image.open(io.BytesIO(buf.getvalue()))
        dec.load()
        got = ImageOps.exif_transpose(dec)
        expected = dec.copy() if EXIF_MAP[orientation] is None else dec.transpose(EXIF_MAP[orientation])
        assert got.mode == expected.mode and got.size == expected.size, (
            f"exif_transpose mapping sai kich thuoc/mode voi orientation {orientation}"
        )
        assert got.tobytes() == expected.tobytes(), (
            f"exif_transpose mapping sai pixel voi orientation {orientation}"
        )


# ------------------------------------------------------------------ ho tro getbbox

def spot_layout(w: int, h: int, kind: str):
    if kind == "one":
        return [(1, 1)]
    if kind == "two":
        return [(0, 0), (w - 1, h - 1)]
    if kind == "center":
        return [(w // 2, h // 2)]
    if kind == "vline":
        return [(2, y) for y in range(h)]
    if kind == "hline":
        return [(x, 1) for x in range(w)]
    if kind == "block":
        return [(x, y) for x in range(w - 2, w) for y in range(h - 2, h)]
    if kind == "edge":
        return [(w - 1, 0)]
    if kind == "diag":
        return [(i, i) for i in range(min(w, h))]
    if kind == "spot23":
        return [(min(2, w - 1), min(3, h - 1))]
    raise AssertionError(f"layout la: {kind}")


def fit_box(w: int, h: int, ow: int, oh: int, cx: float, cy: float):
    """Box (float) theo cong thuc crop cua ImageOps.fit."""
    scale = max(ow / w, oh / h)
    crop_w = ow / scale
    crop_h = oh / scale
    left = (w - crop_w) * cx
    top = (h - crop_h) * cy
    l = max(0.0, min(left, float(w)))
    t = max(0.0, min(top, float(h)))
    r = max(0.0, min(left + crop_w, float(w)))
    b = max(0.0, min(top + crop_h, float(h)))
    return [round(l, 6), round(t, 6), round(r, 6), round(b, 6)]


# ------------------------------------------------------------------ bo ghi mau

class Recorder:
    def __init__(self) -> None:
        self.cases = []
        self.counts = {}

    def add(self, fn, args, run, expect_err=None) -> None:
        try:
            out = run()
        except Exception as e:  # noqa: BLE001 - ghi lai loai loi co chu dich
            got = type(e).__name__
            if expect_err is None:
                raise AssertionError(
                    f"{fn}: loi khong mong doi {got}: {e}; args={short_args(args)}"
                ) from e
            if got != expect_err:
                raise AssertionError(
                    f"{fn}: mong {expect_err}, nhan {got}: {e}; args={short_args(args)}"
                ) from e
            self.cases.append({"fn": fn, "args": args, "err": got})
            self.counts[fn] = self.counts.get(fn, 0) + 1
            return
        if expect_err is not None:
            raise AssertionError(
                f"{fn}: mong loi {expect_err} nhung khong co loi; args={short_args(args)}"
            )
        self.cases.append({"fn": fn, "args": args, "out": out})
        self.counts[fn] = self.counts.get(fn, 0) + 1


def short_args(args) -> str:
    try:
        s = json.dumps(args, separators=(",", ":"), ensure_ascii=False, allow_nan=False)
    except Exception:  # pragma: no cover
        s = repr(args)
    return s if len(s) <= 240 else s[:240] + "..."


# ------------------------------------------------------------------ sinh tat ca mau

def make_cases(seed: int) -> list:
    verify_exif_mapping()
    rng = Rng(seed)
    rec = Recorder()

    def seed_img(mode, w, h):
        return desc_seed(mode, w, h, rng.next())

    def fill_img(mode, w, h):
        return desc_fill(mode, w, h, [rng.byte() for _ in range(CHANNELS[mode])])

    def color_list(mode):
        return [rng.byte() for _ in range(CHANNELS[mode])]

    # ---------------------------------------------------------------- new
    for mode in MODES:
        for (w, h) in [(1, 1), (5, 3), (8, 8), (12, 7), (2, 9)]:
            color = color_list(mode)
            rec.add(
                "new",
                [mode, [w, h], color],
                lambda mode=mode, w=w, h=h, color=color: img_desc(
                    Image.new(mode, (w, h), color[0] if mode == "L" else tuple(color))
                ),
            )
    for mode, (w, h) in [("L", (0, 0)), ("RGB", (0, 5)), ("RGBA", (5, 0))]:
        color = color_list(mode)
        rec.add(
            "new",
            [mode, [w, h], color],
            lambda mode=mode, w=w, h=h, color=color: img_desc(
                Image.new(mode, (w, h), color[0] if mode == "L" else tuple(color))
            ),
        )
    rec.add(
        "new",
        ["RGB", [-1, 5], [1, 2, 3]],
        lambda: Image.new("RGB", (-1, 5), (1, 2, 3)),
        expect_err="ValueError",
    )
    rec.add(
        "new",
        ["RGBA", [4, -2], [1, 2, 3, 4]],
        lambda: Image.new("RGBA", (4, -2), (1, 2, 3, 4)),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- convert
    conv_imgs = [("seed", 4, 3), ("seed", 8, 8), ("fill", 10, 6), ("seed", 1, 1)]
    for sm in MODES:
        for dm in MODES:
            for (kind, w, h) in conv_imgs:
                d = seed_img(sm, w, h) if kind == "seed" else fill_img(sm, w, h)
                rec.add("convert", [d, dm], lambda d=d, dm=dm: img_desc(build(d).convert(dm)))

    # ---------------------------------------------------------------- crop
    for mode in MODES:
        for (w, h) in [(7, 5), (9, 6)]:
            d = seed_img(mode, w, h)
            boxes = [
                [1, 1, w - 1, h - 1],
                [0, 0, w, h],
                [-2, -1, 3, 4],
                [w - 3, h - 2, w + 3, h + 3],
                [w + 2, h + 2, w + 6, h + 6],
                [2, 1, 3, 2],
            ]
            for box in boxes:
                rec.add("crop", [d, box], lambda d=d, box=box: img_desc(build(d).crop(tuple(box))))
    d = seed_img("RGB", 6, 6)
    rec.add(
        "crop",
        [d, [4, 4, 1, 1]],
        lambda d=d: img_desc(build(d).crop((4, 4, 1, 1))),
        expect_err="ValueError",
    )
    d = seed_img("RGBA", 5, 7)
    rec.add(
        "crop",
        [d, [2, 5, 2, 1]],
        lambda d=d: img_desc(build(d).crop((2, 5, 2, 1))),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- paste
    # A: box 2 phan tu, src la anh, khong mask
    for dm in MODES:
        for sm in MODES:
            dst = seed_img(dm, 7, 6)
            src = seed_img(sm, 3, 3)
            rec.add("paste", [dst, src, [1, 1], None], paste_op(dst, src, [1, 1], None))
    for dm, sm, box in [
        ("RGBA", "RGB", [-1, -1]),
        ("RGB", "RGBA", [5, 4]),
        ("L", "L", [0, 0]),
        ("RGBA", "RGB", [2, 0]),
    ]:
        dst = seed_img(dm, 7, 6)
        src = seed_img(sm, 3, 3)
        rec.add("paste", [dst, src, box, None], paste_op(dst, src, box, None))
    # B: box null, src anh, khong mask
    for dm in MODES:
        for sm in MODES:
            dst = seed_img(dm, 7, 6)
            src = seed_img(sm, 2, 4)
            rec.add("paste", [dst, src, None, None], paste_op(dst, src, None, None))
    # C: box null, mask L cung kich thuoc src
    for dm in MODES:
        for sm in MODES:
            dst = seed_img(dm, 7, 6)
            src = seed_img(sm, 2, 4)
            mask = seed_img("L", 2, 4)
            rec.add("paste", [dst, src, None, mask], paste_op(dst, src, None, mask))
    # D: box null, mask RGBA cung kich thuoc src
    for dm in MODES:
        for sm in MODES:
            dst = seed_img(dm, 7, 6)
            src = seed_img(sm, 2, 4)
            mask = seed_img("RGBA", 2, 4)
            rec.add("paste", [dst, src, None, mask], paste_op(dst, src, None, mask))
    # E: box 4 phan tu khop kich thuoc src, khong mask
    for dm in MODES:
        for sm in MODES:
            dst = seed_img(dm, 7, 6)
            src = seed_img(sm, 3, 3)
            box = [1, 1, 4, 4]
            rec.add("paste", [dst, src, box, None], paste_op(dst, src, box, None))
    for dm, sm, box in [
        ("RGB", "RGBA", [-1, -1, 2, 2]),
        ("RGBA", "RGB", [5, 4, 8, 7]),
    ]:
        dst = seed_img(dm, 7, 6)
        src = seed_img(sm, 3, 3)
        rec.add("paste", [dst, src, box, None], paste_op(dst, src, box, None))
    # F: box 4 phan tu + mask L
    for dm, sm in [
        ("RGBA", "RGB"),
        ("RGBA", "RGBA"),
        ("RGB", "RGBA"),
        ("RGB", "RGB"),
        ("L", "L"),
    ]:
        dst = seed_img(dm, 7, 6)
        src = seed_img(sm, 3, 3)
        mask = seed_img("L", 3, 3)
        box = [1, 1, 4, 4]
        rec.add("paste", [dst, src, box, mask], paste_op(dst, src, box, mask))
    # G: box 4 phan tu + mask RGBA (Pillow dung kenh alpha cua mask)
    for dm, sm in [("RGBA", "RGB"), ("RGBA", "RGBA"), ("RGB", "RGB")]:
        dst = seed_img(dm, 7, 6)
        src = seed_img(sm, 3, 3)
        mask = seed_img("RGBA", 3, 3)
        box = [1, 1, 4, 4]
        rec.add("paste", [dst, src, box, mask], paste_op(dst, src, box, mask))
    # H1: src la mau, box 4 phan tu, khong mask
    for mode in MODES:
        for box in ([1, 1, 4, 4], [2, 2, 3, 5]):
            dst = seed_img(mode, 7, 6)
            color = color_list(mode)
            rec.add("paste", [dst, color, box, None], paste_op(dst, color, box, None))
    # H2: src la mau, box 4 phan tu, mask L khop vung box
    for mode in MODES:
        for box in ([1, 1, 4, 4], [2, 2, 3, 5]):
            dst = seed_img(mode, 7, 6)
            color = color_list(mode)
            l, t, r, b = box
            mask = seed_img("L", r - l, b - t)
            rec.add("paste", [dst, color, box, mask], paste_op(dst, color, box, mask))
    # H3: src la mau, box 4 phan tu, mask RGBA khop vung box
    for mode in MODES:
        dst = seed_img(mode, 7, 6)
        color = color_list(mode)
        box = [1, 1, 4, 4]
        mask = seed_img("RGBA", 3, 3)
        rec.add("paste", [dst, color, box, mask], paste_op(dst, color, box, mask))
    # H4: src la mau, box am / vuot bien
    for mode, box in [("RGB", [-1, -1, 3, 3]), ("RGBA", [2, 2, 6, 6])]:
        dst = seed_img(mode, 7, 6)
        color = color_list(mode)
        rec.add("paste", [dst, color, box, None], paste_op(dst, color, box, None))
    # Loi co chu dich
    dst = seed_img("RGB", 7, 6)
    color = color_list("RGB")
    rec.add(
        "paste",
        [dst, color, [1, 1], None],
        paste_op(dst, color, [1, 1], None),
        expect_err="ValueError",
    )
    dst = seed_img("L", 7, 6)
    color = color_list("L")
    rec.add(
        "paste",
        [dst, color, [1, 1], None],
        paste_op(dst, color, [1, 1], None),
        expect_err="ValueError",
    )
    dst = seed_img("RGB", 7, 6)
    src = seed_img("RGB", 3, 3)
    rec.add(
        "paste",
        [dst, src, [1, 1, 5, 5], None],
        paste_op(dst, src, [1, 1, 5, 5], None),
        expect_err="ValueError",
    )
    dst = seed_img("RGBA", 7, 6)
    src = seed_img("RGBA", 2, 2)
    rec.add(
        "paste",
        [dst, src, [1, 1, 4, 4], None],
        paste_op(dst, src, [1, 1, 4, 4], None),
        expect_err="ValueError",
    )
    dst = seed_img("RGB", 7, 6)
    src = seed_img("RGB", 3, 3)
    mask = seed_img("L", 2, 2)
    rec.add(
        "paste",
        [dst, src, None, mask],
        paste_op(dst, src, None, mask),
        expect_err="ValueError",
    )
    dst = seed_img("RGBA", 7, 6)
    src = seed_img("RGBA", 3, 3)
    mask = seed_img("L", 4, 4)
    rec.add(
        "paste",
        [dst, src, None, mask],
        paste_op(dst, src, None, mask),
        expect_err="ValueError",
    )
    dst = seed_img("RGB", 7, 6)
    color = color_list("RGB")
    mask = seed_img("L", 2, 2)
    rec.add(
        "paste",
        [dst, color, [1, 1, 4, 4], mask],
        paste_op(dst, color, [1, 1, 4, 4], mask),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- alpha_composite
    ac_plan = [
        ("RGBA", 8, 8, 3, 3, [(0, 0), (1, 1), (2, 2), (4, 4), (-1, -1), (-3, -3), (6, 6), (7, 7), (8, 8), (20, 20)]),
        ("RGBA", 5, 5, 3, 3, [(0, 0), (2, 1), (-2, -2), (4, 4), (10, 10)]),
        ("RGBA", 12, 7, 2, 4, [(0, 0), (3, 2), (-1, -2), (10, 5), (11, 6), (20, 0)]),
        ("RGBA", 4, 4, 8, 8, [(0, 0), (2, 2), (-2, -2), (5, 5), (-6, -6)]),
        ("RGBA", 6, 6, 4, 4, [(0, 0), (1, 2), (2, 1), (-1, 0), (0, -1), (5, 5)]),
        ("RGBA", 2, 2, 1, 1, [(0, 0), (1, 1), (-1, -1), (2, 2)]),
        ("RGBA", 10, 10, 6, 6, [(3, 3), (0, 5), (-4, -4), (8, 9), (15, 15)]),
    ]
    for dm, dw, dh, sw, sh, dests in ac_plan:
        dst = seed_img(dm, dw, dh)
        src = seed_img(dm, sw, sh)
        for dest in dests:
            dest_arg = [dest[0], dest[1]]
            rec.add(
                "alpha_composite",
                [dst, src, dest_arg],
                alpha_composite_op(dst, src, dest_arg),
            )
    for (sw, sh) in [(3, 3), (4, 5), (8, 8)]:
        dst = seed_img("RGBA", 8, 8)
        src = seed_img("RGBA", sw, sh)
        rec.add("alpha_composite", [dst, src, None], alpha_composite_op(dst, src, None))
    dst = seed_img("RGBA", 6, 6)
    src = seed_img("RGB", 2, 2)
    rec.add(
        "alpha_composite",
        [dst, src, [0, 0]],
        alpha_composite_op(dst, src, [0, 0]),
        expect_err="ValueError",
    )
    dst = seed_img("RGBA", 6, 6)
    src = seed_img("RGB", 2, 2)
    rec.add(
        "alpha_composite",
        [dst, src, [-1, -1]],
        alpha_composite_op(dst, src, [-1, -1]),
        expect_err="ValueError",
    )
    dst = seed_img("RGBA", 6, 6)
    src = seed_img("L", 2, 2)
    rec.add(
        "alpha_composite",
        [dst, src, None],
        alpha_composite_op(dst, src, None),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- composite
    for (w, h) in [(5, 4), (10, 8)]:
        d1 = seed_img("L", w, h)
        d2 = seed_img("L", w, h)
        masks = [
            seed_img("L", w, h),
            desc_fill("L", w, h, [128]),
            desc_fill("L", w, h, [0]),
            desc_fill("L", w, h, [255]),
        ]
        for mask in masks:
            rec.add("composite", [d1, d2, mask], composite_op(d1, d2, mask))
    for (w, h) in [(5, 4), (9, 7)]:
        d1 = seed_img("RGB", w, h)
        d2 = seed_img("RGB", w, h)
        masks = [
            seed_img("L", w, h),
            desc_fill("L", w, h, [128]),
            desc_fill("L", w, h, [64]),
            desc_fill("L", w, h, [200]),
        ]
        for mask in masks:
            rec.add("composite", [d1, d2, mask], composite_op(d1, d2, mask))
    for (w, h) in [(5, 4), (8, 6)]:
        d1 = seed_img("RGBA", w, h)
        d2 = seed_img("RGBA", w, h)
        masks = [
            seed_img("L", w, h),
            desc_fill("L", w, h, [128]),
            desc_fill("L", w, h, [32]),
        ]
        for mask in masks:
            rec.add("composite", [d1, d2, mask], composite_op(d1, d2, mask))
        mask = seed_img("RGBA", w, h)
        rec.add("composite", [d1, d2, mask], composite_op(d1, d2, mask))
    for mode in MODES:
        d1 = seed_img(mode, 5, 4)
        d2 = seed_img(mode, 5, 4)
        mask = seed_img("L", 4, 4)
        rec.add(
            "composite",
            [d1, d2, mask],
            composite_op(d1, d2, mask),
            expect_err="ValueError",
        )

    # ---------------------------------------------------------------- blend
    alphas = [0.0, 1.0, 0.25, 0.5, 0.75, 0.3333, 1.5, -0.2]
    for mode in MODES:
        for i, alpha in enumerate(alphas):
            w, h = ((5, 4) if i % 2 == 0 else (9, 6))
            d1 = seed_img(mode, w, h)
            d2 = seed_img(mode, w, h)
            rec.add(
                "blend",
                [d1, d2, alpha],
                lambda d1=d1, d2=d2, alpha=alpha: img_desc(Image.blend(build(d1), build(d2), alpha)),
            )
    d1 = seed_img("L", 5, 4)
    d2 = seed_img("L", 4, 4)
    rec.add(
        "blend",
        [d1, d2, 0.5],
        lambda d1=d1, d2=d2: img_desc(Image.blend(build(d1), build(d2), 0.5)),
        expect_err="ValueError",
    )
    d1 = seed_img("RGB", 5, 4)
    d2 = seed_img("RGB", 5, 3)
    rec.add(
        "blend",
        [d1, d2, 0.5],
        lambda d1=d1, d2=d2: img_desc(Image.blend(build(d1), build(d2), 0.5)),
        expect_err="ValueError",
    )
    d1 = seed_img("L", 5, 4)
    d2 = seed_img("RGB", 5, 4)
    rec.add(
        "blend",
        [d1, d2, 0.5],
        lambda d1=d1, d2=d2: img_desc(Image.blend(build(d1), build(d2), 0.5)),
        expect_err="ValueError",
    )
    d1 = seed_img("RGB", 5, 4)
    d2 = seed_img("RGBA", 5, 4)
    rec.add(
        "blend",
        [d1, d2, 0.5],
        lambda d1=d1, d2=d2: img_desc(Image.blend(build(d1), build(d2), 0.5)),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- split
    for mode, count in [("L", 2), ("RGB", 5), ("RGBA", 5)]:
        for i in range(count):
            w, h = [(5, 4), (8, 6), (1, 1), (10, 7), (3, 9)][i]
            if i == count - 1:
                d = fill_img(mode, w, h)
            else:
                d = seed_img(mode, w, h)
            rec.add("split", [d], split_op(d))

    # ---------------------------------------------------------------- merge
    for (w, h) in [(3, 2), (7, 5), (1, 1), (10, 8)]:
        bands = [seed_img("L", w, h) for _ in range(3)]
        rec.add("merge", ["RGB", bands], merge_op("RGB", bands))
    for (w, h) in [(3, 2), (7, 5), (1, 1), (10, 8)]:
        bands = [seed_img("L", w, h) for _ in range(4)]
        rec.add("merge", ["RGBA", bands], merge_op("RGBA", bands))
    for (w, h) in [(4, 3), (6, 6)]:
        bands = [seed_img("L", w, h)]
        rec.add("merge", ["L", bands], merge_op("L", bands))
    bands = [seed_img("L", 3, 2), seed_img("L", 4, 2), seed_img("L", 3, 2)]
    rec.add("merge", ["RGB", bands], merge_op("RGB", bands), expect_err="ValueError")
    bands = [
        seed_img("L", 3, 2),
        seed_img("L", 3, 2),
        seed_img("L", 3, 3),
        seed_img("L", 3, 2),
    ]
    rec.add("merge", ["RGBA", bands], merge_op("RGBA", bands), expect_err="ValueError")

    # ---------------------------------------------------------------- putalpha
    pa_sizes = [(4, 3), (7, 5), (1, 1), (9, 6), (12, 8)]
    for mode in ("RGB", "RGBA"):
        for (w, h) in pa_sizes:
            d = seed_img(mode, w, h)
            a = seed_img("L", w, h)
            rec.add("putalpha", [d, a], putalpha_op(d, a))
        for v in [0, 1, 64, 128, 255]:
            d = seed_img(mode, 6, 5)
            rec.add("putalpha", [d, v], putalpha_op(d, v))
    for mode in ("RGB", "RGBA"):
        d = seed_img(mode, 6, 5)
        a = seed_img("L", 2, 2)
        rec.add("putalpha", [d, a], putalpha_op(d, a), expect_err="ValueError")
    for mode in ("RGB", "RGBA"):
        d = seed_img(mode, 6, 5)
        a = seed_img("RGBA", 6, 5)
        rec.add("putalpha", [d, a], putalpha_op(d, a), expect_err="ValueError")

    # ---------------------------------------------------------------- point
    pt_sizes = [(4, 3), (8, 6), (12, 9), (5, 12)]
    for mode, lut_len in [("L", 256), ("RGB", 768), ("RGBA", 1024)]:
        for _ in range(4):
            lut = make_lut(lut_len, rng.next())
            for (w, h) in pt_sizes:
                d = seed_img(mode, w, h)
                rec.add("point", [d, lut], point_op(d, lut))
    for _ in range(2):
        d = seed_img("RGB", 6, 5)
        lut = make_lut(256, rng.next())
        rec.add("point", [d, lut], point_op(d, lut), expect_err="ValueError")

    # ---------------------------------------------------------------- eval
    ev_sizes = [(4, 3), (8, 6), (12, 9), (5, 12)]
    for mode in MODES:
        for li in range(8):
            table = make_lut(256, rng.next())
            w, h = ev_sizes[li % len(ev_sizes)]
            d = seed_img(mode, w, h)
            rec.add("eval", [d, table], eval_op(d, table))

    # ---------------------------------------------------------------- getbbox
    for i, kind in enumerate(["one", "two", "center", "vline", "hline", "block", "edge", "diag"]):
        w, h = ((6, 5) if i % 2 == 0 else (9, 7))
        spots = [
            [x, y, [rng.byte(), rng.byte(), rng.byte(), 255]]
            for x, y in spot_layout(w, h, kind)
        ]
        d = desc_spots("RGBA", w, h, [0, 0, 0, 0], spots)
        rec.add("getbbox", [d], getbbox_op(d))
    d = desc_spots(
        "RGBA",
        6,
        5,
        [0, 0, 0, 0],
        [[1, 1, [255, 128, 0, 0]], [3, 2, [0, 255, 0, 0]]],
    )
    rec.add("getbbox", [d], getbbox_op(d))
    d = desc_spots("RGBA", 6, 5, [0, 0, 0, 0], [[2, 3, [0, 0, 0, 1]]])
    rec.add("getbbox", [d], getbbox_op(d))
    for i, kind in enumerate(["one", "two", "center", "hline", "block", "diag"]):
        w, h = ((6, 5) if i % 2 == 0 else (8, 6))
        spots = [
            [x, y, [rng.byte(), 0, 255]]
            for x, y in spot_layout(w, h, kind)
        ]
        d = desc_spots("RGB", w, h, [0, 0, 0], spots)
        rec.add("getbbox", [d], getbbox_op(d))
    for i, kind in enumerate(["one", "two", "vline", "edge", "block", "spot23"]):
        w, h = ((7, 5) if i % 2 == 0 else (6, 6))
        spots = [
            [x, y, [1 + (rng.byte() % 255)]]
            for x, y in spot_layout(w, h, kind)
        ]
        d = desc_spots("L", w, h, [0], spots)
        rec.add("getbbox", [d], getbbox_op(d))
    for mode, fill in [("L", [5]), ("RGB", [1, 2, 3]), ("RGBA", [1, 2, 3, 4])]:
        d = desc_fill(mode, 5, 4, fill)
        rec.add("getbbox", [d], getbbox_op(d))
    for mode, fill in [("L", [0]), ("RGB", [0, 0, 0]), ("RGBA", [0, 0, 0, 0])]:
        d = desc_fill(mode, 5, 4, fill)
        rec.add("getbbox", [d], getbbox_op(d))
    for mode in MODES:
        d = seed_img(mode, 3, 3)
        rec.add("getbbox", [d], getbbox_op(d))
    d = desc_fill("RGBA", 0, 0, [0, 0, 0, 0])
    rec.add("getbbox", [d], getbbox_op(d))

    # ---------------------------------------------------------------- transpose
    for op in TRANSPOSE_OPS:
        for mode in MODES:
            for (w, h) in [(5, 3), (1, 7), (8, 8)]:
                d = seed_img(mode, w, h)
                rec.add("transpose", [d, op], transpose_op(d, op))

    # ---------------------------------------------------------------- getchannel
    gc_plan = [
        ("L", 0, 5, 4),
        ("L", 0, 8, 6),
        ("RGB", 0, 5, 4),
        ("RGB", 1, 6, 5),
        ("RGB", 2, 7, 3),
        ("RGB", 2, 4, 9),
        ("RGBA", 0, 5, 4),
        ("RGBA", 1, 6, 4),
        ("RGBA", 2, 7, 5),
        ("RGBA", 3, 5, 6),
        ("RGBA", 3, 8, 3),
    ]
    for mode, idx, w, h in gc_plan:
        d = seed_img(mode, w, h)
        rec.add("getchannel", [d, idx], lambda d=d, idx=idx: img_desc(build(d).getchannel(idx)))
    for mode, idx in [("L", 1), ("RGB", 3), ("RGBA", 4)]:
        d = seed_img(mode, 5, 4)
        rec.add(
            "getchannel",
            [d, idx],
            lambda d=d, idx=idx: img_desc(build(d).getchannel(idx)),
            expect_err="ValueError",
        )

    # ---------------------------------------------------------------- resize
    rs_pairs = [
        ((4, 3), (8, 6)),
        ((5, 4), (9, 7)),
        ((10, 8), (4, 3)),
        ((12, 9), (5, 6)),
        ((6, 6), (6, 6)),
        ((8, 5), (4, 5)),
        ((5, 8), (5, 4)),
        ((7, 7), (1, 1)),
        ((1, 1), (3, 2)),
        ((3, 9), (9, 3)),
    ]
    for fname in RESAMPLE:
        for mode in MODES:
            for (sw, sh), (ow, oh) in rs_pairs:
                d = seed_img(mode, sw, sh)
                rec.add("resize", [d, [ow, oh], fname], resize_op(d, ow, oh, fname))
    d = seed_img("RGB", 4, 4)
    rec.add(
        "resize",
        [d, [0, 4], "BILINEAR"],
        resize_op(d, 0, 4, "BILINEAR"),
        expect_err="ValueError",
    )
    d = seed_img("RGBA", 5, 3)
    rec.add(
        "resize",
        [d, [4, 0], "LANCZOS"],
        resize_op(d, 4, 0, "LANCZOS"),
        expect_err="ValueError",
    )

    # ---------------------------------------------------------------- resize_box
    fit_specs = [
        ((10, 6), (5, 5), (0.5, 0.5), "LANCZOS", "L"),
        ((10, 6), (5, 5), (0.0, 0.0), "BICUBIC", "RGB"),
        ((10, 6), (5, 5), (1.0, 0.0), "BILINEAR", "RGBA"),
        ((10, 6), (5, 5), (0.0, 1.0), "NEAREST", "RGB"),
        ((8, 12), (6, 4), (0.5, 0.5), "BOX", "RGBA"),
        ((8, 12), (6, 4), (1.0, 1.0), "LANCZOS", "L"),
        ((9, 9), (4, 7), (0.5, 0.5), "BICUBIC", "RGB"),
        ((15, 10), (6, 6), (0.25, 0.75), "LANCZOS", "RGBA"),
    ]
    for (sw, sh), (ow, oh), (cx, cy), fname, mode in fit_specs:
        d = seed_img(mode, sw, sh)
        box = fit_box(sw, sh, ow, oh, cx, cy)
        rec.add(
            "resize_box",
            [d, [ow, oh], fname, box],
            resize_box_op(d, ow, oh, fname, box),
        )
    hand_specs = [
        ((10, 8), (5, 4), "NEAREST", "L", [0.0, 0.0, 10.0, 8.0]),
        ((10, 8), (5, 4), "BILINEAR", "RGB", [0.0, 0.0, 10.0, 8.0]),
        ((10, 8), (5, 4), "LANCZOS", "RGBA", [0.0, 0.0, 10.0, 8.0]),
        ((10, 8), (5, 4), "BICUBIC", "L", [1.5, 0.5, 8.5, 7.5]),
        ((10, 8), (5, 4), "LANCZOS", "RGB", [1.5, 0.5, 8.5, 7.5]),
        ((10, 8), (5, 4), "BILINEAR", "RGBA", [1.5, 0.5, 8.5, 7.5]),
        ((10, 8), (5, 4), "BOX", "L", [2.0, 2.0, 6.0, 5.0]),
        ((10, 8), (5, 4), "LANCZOS", "RGB", [2.0, 2.0, 6.0, 5.0]),
        ((10, 8), (5, 4), "NEAREST", "RGBA", [2.0, 2.0, 6.0, 5.0]),
        ((10, 8), (5, 4), "BICUBIC", "L", [0.0, 0.0, 5.0, 4.0]),
        ((10, 8), (5, 4), "BILINEAR", "RGB", [0.25, 0.75, 9.75, 7.25]),
        ((12, 9), (3, 6), "LANCZOS", "RGBA", [0.0, 0.0, 6.0, 9.0]),
    ]
    for (sw, sh), (ow, oh), fname, mode, box in hand_specs:
        d = seed_img(mode, sw, sh)
        rec.add(
            "resize_box",
            [d, [ow, oh], fname, box],
            resize_box_op(d, ow, oh, fname, box),
        )

    # ---------------------------------------------------------------- fit
    for method in RESAMPLE:
        for mode in MODES:
            d = seed_img(mode, 10, 6)
            rec.add("fit", [d, [5, 5], method, [0.5, 0.5]], fit_op(d, [5, 5], method, [0.5, 0.5]))
    for method in RESAMPLE:
        for mode in MODES:
            d = seed_img(mode, 7, 11)
            rec.add("fit", [d, [6, 4], method, [0.0, 1.0]], fit_op(d, [6, 4], method, [0.0, 1.0]))
    centers = [[0.0, 0.0], [0.0, 0.5], [1.0, 0.0], [1.0, 1.0], [0.25, 0.75], [1.0, 0.5]]
    cmodes = ["L", "RGB", "RGBA", "RGBA", "RGB", "L"]
    cmethods = ["LANCZOS", "BICUBIC", "BILINEAR", "NEAREST", "BOX", "LANCZOS"]
    for centering, mode, method in zip(centers, cmodes, cmethods):
        d = seed_img(mode, 9, 7)
        rec.add("fit", [d, [4, 6], method, centering], fit_op(d, [4, 6], method, centering))

    # ---------------------------------------------------------------- contain
    for method in RESAMPLE:
        for mode in MODES:
            d = seed_img(mode, 10, 6)
            rec.add("contain", [d, [5, 5], method], contain_op(d, [5, 5], method))
    for method in RESAMPLE:
        for mode in MODES:
            d = seed_img(mode, 3, 7)
            rec.add("contain", [d, [8, 4], method], contain_op(d, [8, 4], method))

    # ---------------------------------------------------------------- autocontrast
    for cutoff in [0, 1, 5, 10, 50]:
        for kind in ("seed", "fill"):
            if kind == "seed":
                d = seed_img("L", 6, 5)
            else:
                d = desc_fill("L", 5, 4, [100])
            rec.add("autocontrast", [d, cutoff], autocontrast_op(d, cutoff))
            if kind == "seed":
                d = seed_img("RGB", 6, 5)
            else:
                d = desc_fill("RGB", 5, 4, [100, 120, 140])
            rec.add("autocontrast", [d, cutoff], autocontrast_op(d, cutoff))
    for cutoff in (0, 5):
        d = seed_img("RGBA", 6, 5)
        rec.add(
            "autocontrast",
            [d, cutoff],
            autocontrast_op(d, cutoff),
            expect_err="OSError",
        )

    # ---------------------------------------------------------------- exif_transpose
    for oi, orientation in enumerate(range(1, 9)):
        for mi, mode in enumerate(MODES):
            w, h = ((6, 4) if (oi + mi) % 2 == 0 else (4, 6))
            d = seed_img(mode, w, h)
            rec.add(
                "exif_transpose",
                [d, orientation],
                lambda d=d, orientation=orientation: img_desc(apply_exif_transpose(build(d), orientation)),
            )
    for orientation, mode in [(1, "RGBA"), (3, "RGB"), (6, "L"), (8, "RGBA")]:
        d = seed_img(mode, 9, 5)
        rec.add(
            "exif_transpose",
            [d, orientation],
            lambda d=d, orientation=orientation: img_desc(apply_exif_transpose(build(d), orientation)),
        )

    # ---------------------------------------------------------------- decode
    def add_decode(data, lossy=False, expect_err=None):
        args = [{"$b": data.hex()}]
        rec.add(
            "decode",
            args,
            lambda data=data, lossy=lossy: decode_out(data, lossy=lossy),
            expect_err=expect_err,
        )

    for mode in MODES:
        for (w, h) in [(4, 3), (11, 7), (17, 9), (24, 16)]:
            data = save_bytes(build(seed_img(mode, w, h)), "PNG")
            add_decode(data)
    for mode, (w, h), fill in [
        ("L", (5, 5), [77]),
        ("RGB", (6, 4), [10, 20, 30]),
        ("RGBA", (7, 3), [1, 2, 3, 4]),
    ]:
        data = save_bytes(build(desc_fill(mode, w, h, fill)), "PNG")
        add_decode(data)
    for (w, h) in [(8, 8), (9, 7)]:
        im = build(seed_img("RGB", w, h))
        p_im = im.convert("P", palette=Image.Palette.ADAPTIVE, colors=64)
        data = save_bytes(p_im, "PNG")
        add_decode(data)
        data = save_bytes(p_im, "PNG", transparency=0)
        add_decode(data)
    for mode in ("RGB", "RGBA"):
        data = save_bytes(build(seed_img(mode, 31, 31)), "PNG")
        add_decode(data)

    for (w, h) in [(1, 1), (4, 3), (8, 5), (16, 11), (24, 18)]:
        data = save_bytes(build(seed_img("RGB", w, h)), "BMP")
        add_decode(data)
    for (w, h) in [(5, 4), (9, 6), (17, 9)]:
        data = save_bytes(build(seed_img("L", w, h)), "BMP")
        add_decode(data)

    for (w, h), q in [
        ((8, 6), 85),
        ((16, 12), 95),
        ((24, 18), 75),
        ((31, 31), 85),
        ((5, 7), 95),
    ]:
        data = save_bytes(build(seed_img("RGB", w, h)), "JPEG", quality=q)
        add_decode(data, lossy=True)
    for (w, h), q in [((6, 5), 85), ((12, 9), 95), ((24, 16), 75)]:
        data = save_bytes(build(seed_img("L", w, h)), "JPEG", quality=q)
        add_decode(data, lossy=True)

    webp_specs = [
        ("RGB", 8, 6, dict(quality=80), True),
        ("RGB", 20, 14, dict(quality=80), True),
        ("RGB", 7, 5, dict(lossless=True, quality=100), False),
        ("RGB", 18, 11, dict(lossless=True, quality=100), False),
        ("RGB", 4, 4, dict(lossless=True, quality=100), False),
        ("RGBA", 6, 6, dict(lossless=True, quality=100), False),
        ("RGBA", 19, 13, dict(lossless=True, quality=100), False),
        ("RGBA", 3, 8, dict(lossless=True, quality=100), False),
        ("RGBA", 9, 7, dict(quality=80), True),
        ("RGBA", 21, 15, dict(quality=80), True),
    ]
    for mode, w, h, opts, lossy in webp_specs:
        data = save_bytes(build(seed_img(mode, w, h)), "WEBP", **opts)
        add_decode(data, lossy=lossy)

    d1 = seed_img("RGB", 9, 7)
    d2 = seed_img("RGB", 9, 7)
    gif_decode_specs = [
        (
            [Image.new("RGB", (8, 8), (255, 0, 0)), Image.new("RGB", (8, 8), (0, 255, 0)), Image.new("RGB", (8, 8), (0, 0, 255))],
            dict(duration=[50, 100, 250], disposal=0),
        ),
        ([build(d1), build(d2)], dict(duration=100, disposal=1)),
        ([Image.new("L", (6, 4), 10), Image.new("L", (6, 4), 200)], dict(duration=150, disposal=0)),
        (make_p_frames(), dict(duration=120, transparency=0, disposal=2)),
    ]
    for frames, gkw in gif_decode_specs:
        data = make_gif_bytes(frames, **gkw)
        add_decode(data)

    bad_inputs = [b"", b"not an image", xorshift_bytes(987654321, 32)]
    for bad in bad_inputs:
        add_decode(bad, expect_err="UnidentifiedImageError")

    # ---------------------------------------------------------------- decode_exif
    for orientation in range(1, 9):
        data = exif_jpeg(seed_img("RGB", 8, 6), orientation)
        rec.add(
            "decode_exif",
            [{"$b": data.hex()}],
            lambda data=data: decode_exif_out(data),
        )
    data = exif_jpeg(seed_img("RGB", 10, 5), None)
    rec.add("decode_exif", [{"$b": data.hex()}], lambda data=data: decode_exif_out(data))

    # ---------------------------------------------------------------- decode_gif
    def add_gif_case(frames, durations=None, expected_durations=None, expected_frames=None, **kwargs):
        data = make_gif_bytes(frames, duration=durations, **kwargs)
        out = gif_frames_out(data)
        if expected_frames is not None:
            assert len(out["frames"]) == expected_frames, (
                f"so khung GIF {len(out['frames'])} != {expected_frames}"
            )
        if expected_durations is not None:
            got = [f["duration_ms"] for f in out["frames"]]
            assert got == expected_durations, f"duration GIF {got} != {expected_durations}"
        rec.add("decode_gif", [{"$b": data.hex()}], lambda data=data: gif_frames_out(data))

    rgb_frames = [
        Image.new("RGB", (8, 8), (255, 0, 0)),
        Image.new("RGB", (8, 8), (0, 255, 0)),
        Image.new("RGB", (8, 8), (0, 0, 255)),
    ]
    add_gif_case(rgb_frames, [50, 100, 250], expected_durations=[50, 100, 250], expected_frames=3, disposal=0)
    add_gif_case(
        [Image.new("RGB", (6, 4), c) for c in [(255, 0, 0), (0, 255, 0), (0, 0, 255)]],
        100,
        expected_durations=[100, 100, 100],
        expected_frames=3,
        disposal=1,
    )
    add_gif_case(rgb_frames, [0, 50, 100], expected_durations=[0, 50, 100], expected_frames=3, disposal=2)
    add_gif_case(rgb_frames, [250, 0, 0], expected_durations=[250, 0, 0], expected_frames=3, disposal=3)
    add_gif_case(rgb_frames, expected_durations=[0, 0, 0], expected_frames=3, disposal=0)
    add_gif_case(
        [Image.new("L", (6, 4), v) for v in [0, 128, 255]],
        [10, 20, 30],
        expected_durations=[10, 20, 30],
        expected_frames=3,
        disposal=0,
    )
    pat_frames = [build(seed_img("RGB", 12, 9)) for _ in range(3)]
    add_gif_case(pat_frames, [100, 200, 300], expected_durations=[100, 200, 300], expected_frames=3, disposal=1)
    pf = make_p_frames()
    add_gif_case(pf, [80, 120, 160], expected_durations=[80, 120, 160], expected_frames=3, transparency=0, disposal=2)
    add_gif_case(pf, 50, expected_durations=[50, 50, 50], expected_frames=3, transparency=0, disposal=1)
    add_gif_case(pf, [10, 20, 30], expected_durations=[10, 20, 30], expected_frames=3, transparency=0, disposal=0)
    add_gif_case(pf, [100, 100, 100], expected_durations=[100, 100, 100], expected_frames=3, transparency=0, disposal=3)
    partial = [
        Image.new("RGB", (8, 8), (255, 0, 0)),
        Image.new("RGB", (4, 4), (0, 255, 0)),
        Image.new("RGB", (8, 8), (0, 0, 255)),
    ]
    add_gif_case(partial, [100, 100, 100], expected_durations=[100, 100, 100], expected_frames=3, disposal=1)
    add_gif_case(partial, [60, 120, 180], expected_durations=[60, 120, 180], expected_frames=3, disposal=2)
    add_gif_case(
        [Image.new("RGB", (5, 5), (10, 20, 30))],
        100,
        expected_durations=[100],
        expected_frames=1,
    )

    # ---------------------------------------------------------------- encode_png
    for mode in MODES:
        for (w, h) in [(5, 4), (16, 9), (32, 24), (64, 48)]:
            d = seed_img(mode, w, h)
            rec.add("encode_png", [d], encode_png_op(d))

    # ---------------------------------------------------------------- encode_jpeg
    for (w, h), q in [
        ((8, 6), 50),
        ((8, 6), 75),
        ((16, 12), 85),
        ((16, 12), 95),
        ((24, 18), 85),
        ((31, 31), 95),
        ((5, 7), 50),
        ((11, 9), 75),
    ]:
        d = seed_img("RGB", w, h)
        rec.add("encode_jpeg", [d, q], encode_jpeg_op(d, q))
    for (w, h), q in [((6, 5), 50), ((12, 9), 75), ((12, 9), 85), ((24, 16), 95)]:
        d = seed_img("L", w, h)
        rec.add("encode_jpeg", [d, q], encode_jpeg_op(d, q))
    for (w, h), q in [((8, 8), 85), ((7, 5), 75)]:
        d = seed_img("RGBA", w, h)
        rec.add("encode_jpeg", [d, q], encode_jpeg_op(d, q), expect_err="OSError")

    # ---------------------------------------------------------------- gaussian_blur
    radii = [
        (1.0, 1.0),
        (2.0, 2.0),
        (3.0, 3.0),
        (0.0, 0.0),
        (0.5, 0.5),
        (1.5, 2.5),
        (4.0, 4.0),
        (5.0, 5.0),
        (0.0, 2.0),
        (3.0, 0.0),
        (6.0, 1.0),
    ]

    def gauss_op(d, rx, ry):
        def run():
            return img_desc(build(d).filter(ImageFilter.GaussianBlur(radius=(rx, ry))))
        return run

    for mode in MODES:
        for (rx, ry) in radii:
            for (w, h) in [(8, 6), (13, 10)]:
                d = seed_img(mode, w, h)
                rec.add("gaussian_blur", [d, rx, ry], gauss_op(d, rx, ry))

    # ---------------------------------------------------------------- max_filter
    for size in (1, 3, 5):
        for mode in MODES:
            for (w, h) in [(7, 5), (4, 4)]:
                d = seed_img(mode, w, h)
                rec.add(
                    "max_filter",
                    [d, size],
                    lambda d=d, size=size: img_desc(build(d).filter(ImageFilter.MaxFilter(size))),
                )
    for mode in MODES:
        fill = [3] if mode == "L" else ([3, 4, 5] if mode == "RGB" else [3, 4, 5, 6])
        d = desc_fill(mode, 5, 5, fill)
        rec.add(
            "max_filter",
            [d, 3],
            lambda d=d: img_desc(build(d).filter(ImageFilter.MaxFilter(3))),
        )

    # ---------------------------------------------------------------- multiply/lighter/darker/screen
    for fn in ("multiply", "lighter", "darker", "screen"):
        for mode in MODES:
            for (w, h) in [(4, 3), (8, 6), (12, 9)]:
                d1 = seed_img(mode, w, h)
                d2 = seed_img(mode, w, h)
                rec.add(
                    fn,
                    [d1, d2],
                    lambda fn=fn, d1=d1, d2=d2: img_desc(
                        getattr(ImageChops, fn)(build(d1), build(d2))
                    ),
                )

    # ---------------------------------------------------------------- subtract/add
    combos = [
        (1.0, 0),
        (2.0, -10),
        (0.5, 10),
        (1.0, -10),
        (1.0, 10),
        (2.0, 0),
        (0.5, -10),
        (2.0, 10),
        (0.5, 0),
    ]
    c_sizes = [(4, 3), (7, 5), (9, 6)]
    extras = [
        ("RGB", 5, 4, 1.0, 0),
        ("RGBA", 6, 5, 2.0, -10),
        ("L", 7, 4, 0.5, 10),
        ("RGBA", 8, 6, 1.0, -10),
        ("RGB", 6, 6, 2.0, 10),
    ]
    for fn in ("subtract", "add"):
        for i, (scale, offset) in enumerate(combos):
            mode = MODES[i % 3]
            w, h = c_sizes[i % len(c_sizes)]
            d1 = seed_img(mode, w, h)
            d2 = seed_img(mode, w, h)
            rec.add(
                fn,
                [d1, d2, scale, offset],
                lambda fn=fn, d1=d1, d2=d2, scale=scale, offset=offset: img_desc(
                    getattr(ImageChops, fn)(build(d1), build(d2), scale, offset)
                ),
            )
        for mode, w, h, scale, offset in extras:
            d1 = seed_img(mode, w, h)
            d2 = seed_img(mode, w, h)
            rec.add(
                fn,
                [d1, d2, scale, offset],
                lambda fn=fn, d1=d1, d2=d2, scale=scale, offset=offset: img_desc(
                    getattr(ImageChops, fn)(build(d1), build(d2), scale, offset)
                ),
            )

    # ---------------------------------------------------------------- ImageDraw
    # Cac ca draw_* dung tham so:
    #   draw_line              [anh, ink_mode, diem, fill, width, joint]
    #   draw_point             [anh, ink_mode, diem, fill]
    #   draw_rectangle         [anh, ink_mode, bbox, fill|null, outline|null, width]
    #   draw_rounded_rectangle [anh, ink_mode, bbox, radius, fill|null, outline|null,
    #                           width, corners|null]
    #   draw_ellipse           [anh, ink_mode, bbox, fill|null, outline|null, width]
    #   draw_arc               [anh, ink_mode, bbox, start, end, fill, width]
    #   draw_polygon           [anh, ink_mode, diem, fill|null, outline|null, width]
    # ink_mode = "plain" (ImageDraw.Draw(im)) hoac "RGBA" (Draw(im, "RGBA")).
    # diem = [[x,y],...]; bbox = [x0,y0,x1,y1]; corners = [4 bool] hoac null.
    # fill/outline = mang kenh mau (L: 1; RGB/RGBA: 3 hoac 4, thieu alpha = 255).

    def dcolor(mode, ink_mode="plain", alpha=None, n=3):
        if mode == "L":
            return [rng.byte()]
        if ink_mode == "RGBA" or alpha is not None or n == 4:
            a = rng.byte() if alpha is None else alpha
            return [rng.byte(), rng.byte(), rng.byte(), a]
        return [rng.byte(), rng.byte(), rng.byte()]

    def tc(c):
        return None if c is None else tuple(c)

    def add_draw(fn, d, ink_mode, rest, call, expect_err=None):
        args = [d, ink_mode] + rest

        def run(d=d, ink_mode=ink_mode, call=call):
            im = build(d)
            dr = ImageDraw.Draw(im, "RGBA" if ink_mode == "RGBA" else None)
            call(dr)
            return img_desc(im)

        rec.add(fn, args, run, expect_err=expect_err)

    def add_line(d, ink_mode, pts, fill, width, joint=None, expect_err=None):
        add_draw(
            "draw_line",
            d,
            ink_mode,
            [pts, fill, width, joint],
            lambda dr, pts=pts, fill=fill, width=width, joint=joint: dr.line(
                [tuple(p) for p in pts], fill=tc(fill), width=width, joint=joint
            ),
            expect_err,
        )

    def add_point(d, ink_mode, pts, fill, expect_err=None):
        add_draw(
            "draw_point",
            d,
            ink_mode,
            [pts, fill],
            lambda dr, pts=pts, fill=fill: dr.point(
                [tuple(p) for p in pts], fill=tc(fill)
            ),
            expect_err,
        )

    def add_rect(d, ink_mode, bbox, fill, outline, width, expect_err=None):
        add_draw(
            "draw_rectangle",
            d,
            ink_mode,
            [bbox, fill, outline, width],
            lambda dr, bbox=bbox, fill=fill, outline=outline, width=width: dr.rectangle(
                tuple(bbox), fill=tc(fill), outline=tc(outline), width=width
            ),
            expect_err,
        )

    def add_rrect(d, ink_mode, bbox, radius, fill, outline, width, corners, expect_err=None):
        add_draw(
            "draw_rounded_rectangle",
            d,
            ink_mode,
            [bbox, radius, fill, outline, width, corners],
            lambda dr, bbox=bbox, radius=radius, fill=fill, outline=outline, width=width, corners=corners: dr.rounded_rectangle(
                tuple(bbox),
                radius=radius,
                fill=tc(fill),
                outline=tc(outline),
                width=width,
                corners=(tuple(corners) if corners is not None else None),
            ),
            expect_err,
        )

    def add_ellipse(d, ink_mode, bbox, fill, outline, width, expect_err=None):
        add_draw(
            "draw_ellipse",
            d,
            ink_mode,
            [bbox, fill, outline, width],
            lambda dr, bbox=bbox, fill=fill, outline=outline, width=width: dr.ellipse(
                tuple(bbox), fill=tc(fill), outline=tc(outline), width=width
            ),
            expect_err,
        )

    def add_arc(d, ink_mode, bbox, start, end, fill, width, expect_err=None):
        add_draw(
            "draw_arc",
            d,
            ink_mode,
            [bbox, start, end, fill, width],
            lambda dr, bbox=bbox, start=start, end=end, fill=fill, width=width: dr.arc(
                tuple(bbox), start, end, fill=tc(fill), width=width
            ),
            expect_err,
        )

    def add_polygon(d, ink_mode, pts, fill, outline, width, expect_err=None):
        add_draw(
            "draw_polygon",
            d,
            ink_mode,
            [pts, fill, outline, width],
            lambda dr, pts=pts, fill=fill, outline=outline, width=width: dr.polygon(
                [tuple(p) for p in pts], fill=tc(fill), outline=tc(outline), width=width
            ),
            expect_err,
        )

    tri = [[2, 2], [13, 3], [7, 10]]
    concave = [[2, 2], [12, 2], [12, 6], [6, 6], [6, 10], [2, 10]]
    square = [[3, 3], [11, 3], [11, 9], [3, 9]]
    bb = [2, 1, 13, 10]
    pts_misc = [[1, 1], [7, 5], [14, 10]]
    pts_frac = [[1.7, 2.3], [11.9, 8.6], [6.5, 3.5]]
    pts_neg = [[-3, -2], [10, 6], [18, 15]]
    pts_oob = [[25, 20], [40, 30]]
    bb_frac = [1.6, 2.4, 12.7, 9.6]
    bb_neg = [-3.5, -2.5, 10.5, 8.5]
    bb_oob = [30, 25, 40, 35]

    # point
    for mode in MODES:
        add_point(seed_img(mode, 16, 12), "plain", pts_misc, dcolor(mode))
    add_point(seed_img("RGBA", 16, 12), "plain", pts_misc, dcolor("RGBA", n=3))
    add_point(seed_img("RGBA", 16, 12), "plain", pts_frac, dcolor("RGBA", n=4))
    add_point(seed_img("RGB", 16, 12), "RGBA", pts_misc, dcolor("RGB", "RGBA", alpha=128))
    add_point(seed_img("RGB", 16, 12), "RGBA", pts_frac, dcolor("RGB", "RGBA", alpha=0))
    add_point(seed_img("RGB", 16, 12), "RGBA", pts_neg, dcolor("RGB", "RGBA", alpha=255))
    add_point(seed_img("RGBA", 16, 12), "RGBA", pts_misc, dcolor("RGBA", "RGBA", alpha=77))
    add_point(seed_img("RGB", 16, 12), "plain", [[-0.5, -0.5], [2.9, 3.9], [-1.2, 2.2]], dcolor("RGB"))
    add_point(seed_img("L", 16, 12), "plain", [[1000, -1000], [1000000, 1000000]], dcolor("L"))
    add_point(seed_img("L", 16, 12), "RGBA", pts_misc, dcolor("L"), expect_err="ValueError")

    # line
    add_line(seed_img("L", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("L"), 0)
    add_line(seed_img("L", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("L"), 1)
    add_line(seed_img("L", 16, 12), "plain", pts_misc, dcolor("L"), 1)
    add_line(seed_img("RGB", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("RGB"), 2)
    add_line(seed_img("RGB", 16, 12), "plain", pts_misc, dcolor("RGB"), 3)
    add_line(seed_img("RGBA", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("RGBA", n=4), 1)
    add_line(seed_img("RGBA", 16, 12), "plain", pts_misc, dcolor("RGBA", n=4), 5)
    add_line(seed_img("RGB", 16, 12), "RGBA", [[2, 2], [12, 7]], dcolor("RGB", "RGBA", alpha=128), 1)
    add_line(seed_img("RGB", 16, 12), "RGBA", pts_misc, dcolor("RGB", "RGBA", alpha=100), 5, "curve")
    add_line(seed_img("RGB", 16, 12), "RGBA", [[1, 1], [8, 2], [13, 9], [4, 10]], dcolor("RGB", "RGBA", alpha=180), 5, "curve")
    add_line(seed_img("RGB", 16, 12), "plain", [[1, 1], [8, 2], [13, 9], [4, 10]], dcolor("RGB"), 7, "curve")
    add_line(seed_img("RGB", 16, 12), "plain", [[1, 1], [8, 2], [13, 9], [4, 10]], dcolor("RGB"), 9, "curve")
    add_line(seed_img("L", 16, 12), "plain", pts_misc, dcolor("L"), 5)
    add_line(seed_img("RGB", 16, 12), "plain", pts_frac, dcolor("RGB"), 1)
    add_line(seed_img("RGB", 16, 12), "plain", pts_neg, dcolor("RGB"), 2)
    add_line(seed_img("RGBA", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("RGBA", n=4), 0)
    add_line(seed_img("RGB", 16, 12), "plain", [[2, 2], [12, 7]], dcolor("RGB"), 5, None)
    add_line(seed_img("RGB", 16, 12), "RGBA", [[2, 2], [8, 4], [13, 10]], dcolor("RGB", "RGBA", alpha=90), 7, "curve")
    add_line(seed_img("L", 16, 12), "plain", [[5, 5]], dcolor("L"), 1)
    add_line(seed_img("L", 16, 12), "RGBA", [[2, 2], [12, 7]], dcolor("L"), 1, expect_err="ValueError")

    # rectangle
    for mode in MODES:
        ncomp = 4 if mode == "RGBA" else 3
        add_rect(seed_img(mode, 16, 12), "plain", bb, dcolor(mode, n=ncomp), None, 1)
        add_rect(seed_img(mode, 16, 12), "plain", bb, None, dcolor(mode, n=ncomp), 1)
        add_rect(seed_img(mode, 16, 12), "plain", bb, dcolor(mode, n=ncomp), dcolor(mode, n=ncomp), 1)
    add_rect(seed_img("RGB", 16, 12), "plain", bb, None, dcolor("RGB"), 2)
    add_rect(seed_img("RGB", 16, 12), "plain", bb, dcolor("RGB"), dcolor("RGB"), 3)
    add_rect(seed_img("RGB", 16, 12), "plain", bb, None, dcolor("RGB"), 5)
    add_rect(seed_img("RGB", 16, 12), "plain", bb, dcolor("RGB"), dcolor("RGB"), 0)
    add_rect(seed_img("RGB", 16, 12), "plain", bb, None, None, 1)
    add_rect(seed_img("RGB", 16, 12), "plain", bb_frac, dcolor("RGB"), None, 1)
    add_rect(seed_img("RGB", 16, 12), "plain", bb_frac, None, dcolor("RGB"), 2)
    add_rect(seed_img("RGB", 16, 12), "plain", bb_neg, dcolor("RGB"), dcolor("RGB"), 2)
    c = dcolor("RGB")
    add_rect(seed_img("RGB", 16, 12), "plain", bb, c, c, 2)
    add_rect(seed_img("RGB", 16, 12), "RGBA", bb, dcolor("RGB", "RGBA", alpha=128), None, 1)
    add_rect(seed_img("RGB", 16, 12), "RGBA", bb, None, dcolor("RGB", "RGBA", alpha=64), 2)
    add_rect(seed_img("RGBA", 16, 12), "RGBA", bb, dcolor("RGBA", "RGBA", n=4), dcolor("RGBA", "RGBA", n=4), 1)
    add_rect(seed_img("L", 16, 12), "plain", bb_neg, dcolor("L"), dcolor("L"), 2)
    add_rect(seed_img("RGB", 16, 12), "plain", [12, 2, 3, 9], dcolor("RGB"), dcolor("RGB"), 1, expect_err="ValueError")
    add_rect(seed_img("RGB", 16, 12), "plain", [2, 9, 12, 3], dcolor("RGB"), None, 1, expect_err="ValueError")
    add_rect(seed_img("L", 16, 12), "RGBA", bb, dcolor("L"), None, 1, expect_err="ValueError")

    # rounded_rectangle
    add_rrect(seed_img("L", 16, 12), "plain", bb, 2, dcolor("L"), None, 1, None)
    add_rrect(seed_img("L", 16, 12), "plain", bb, 2, None, dcolor("L"), 1, None)
    add_rrect(seed_img("L", 16, 12), "plain", bb, 3, dcolor("L"), dcolor("L"), 2, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, dcolor("RGB"), None, 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, None, dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 3, dcolor("RGB"), dcolor("RGB"), 2, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 0, dcolor("RGB"), dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, dcolor("RGB"), dcolor("RGB"), 1, [False, False, False, False])
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, dcolor("RGB"), None, 1, [True, False, False, False])
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, None, dcolor("RGB"), 1, [False, True, True, False])
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, dcolor("RGB"), dcolor("RGB"), 1, [True, True, False, False])
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 50, dcolor("RGB"), dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", [2, 2, 8, 10], 4, dcolor("RGB"), dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", [2, 2, 14, 8], 4, dcolor("RGB"), dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", [1.6, 2.4, 12.7, 9.6], 2.5, dcolor("RGB"), dcolor("RGB"), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", [-3.5, -2.5, 10.5, 8.5], 3, dcolor("RGB"), dcolor("RGB"), 2, None)
    add_rrect(seed_img("RGBA", 16, 12), "plain", bb, 2, dcolor("RGBA", n=4), None, 1, None)
    add_rrect(seed_img("RGBA", 16, 12), "RGBA", bb, 2, None, dcolor("RGBA", "RGBA", n=4), 1, None)
    add_rrect(seed_img("RGB", 16, 12), "RGBA", bb, 2, dcolor("RGB", "RGBA", alpha=128), None, 1, None)
    add_rrect(seed_img("RGB", 16, 12), "RGBA", bb, 3, dcolor("RGB", "RGBA", alpha=200), dcolor("RGB", "RGBA", alpha=150), 2, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 4, None, dcolor("RGB"), 3, None)
    add_rrect(seed_img("RGB", 16, 12), "plain", bb, 2, dcolor("RGB"), None, 1, [False, False, True, True])
    add_rrect(seed_img("RGB", 16, 12), "plain", [12, 2, 3, 9], 2, dcolor("RGB"), None, 1, None, expect_err="ValueError")
    add_rrect(seed_img("L", 16, 12), "RGBA", bb, 2, dcolor("L"), None, 1, None, expect_err="ValueError")

    # ellipse
    for mode in MODES:
        ncomp = 4 if mode == "RGBA" else 3
        add_ellipse(seed_img(mode, 16, 12), "plain", bb, dcolor(mode, n=ncomp), None, 1)
        add_ellipse(seed_img(mode, 16, 12), "plain", bb, None, dcolor(mode, n=ncomp), 1)
        add_ellipse(seed_img(mode, 16, 12), "plain", bb, dcolor(mode, n=ncomp), dcolor(mode, n=ncomp), 1)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb, None, dcolor("RGB"), 2)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb, None, dcolor("RGB"), 3)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb, None, dcolor("RGB"), 5)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb, dcolor("RGB"), dcolor("RGB"), 0)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb_frac, dcolor("RGB"), None, 1)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb_frac, None, dcolor("RGB"), 2)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb_neg, dcolor("RGB"), dcolor("RGB"), 2)
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb_oob, dcolor("RGB"), dcolor("RGB"), 1)
    add_ellipse(seed_img("RGB", 16, 12), "plain", [5, 1, 5, 9], None, None, 1)
    c = dcolor("RGB")
    add_ellipse(seed_img("RGB", 16, 12), "plain", bb, c, c, 2)
    add_ellipse(seed_img("RGB", 16, 12), "RGBA", bb, dcolor("RGB", "RGBA", alpha=128), None, 1)
    add_ellipse(seed_img("RGB", 16, 12), "RGBA", bb, None, dcolor("RGB", "RGBA", alpha=64), 2)
    add_ellipse(seed_img("RGBA", 16, 12), "RGBA", bb, dcolor("RGBA", "RGBA", n=4), dcolor("RGBA", "RGBA", n=4), 1)
    add_ellipse(seed_img("L", 16, 12), "plain", [0, 0, 15, 11], dcolor("L"), None, 1)
    add_ellipse(seed_img("L", 16, 12), "RGBA", bb, dcolor("L"), None, 1, expect_err="ValueError")
    add_ellipse(seed_img("RGB", 16, 12), "plain", [12, 2, 3, 9], dcolor("RGB"), None, 1, expect_err="ValueError")

    # arc
    add_arc(seed_img("L", 16, 12), "plain", bb, 0, 90, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, 90, 270, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, 270, 90, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, 0, 360, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, 45, 45, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, -90, 90, dcolor("L"), 1)
    add_arc(seed_img("L", 16, 12), "plain", bb, 360, 450, dcolor("L"), 1)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 0, 90, dcolor("RGB"), 1)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 90, 270, dcolor("RGB"), 1)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 180, 360, dcolor("RGB"), 2)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 30, 300, dcolor("RGB"), 3)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 0, 360, dcolor("RGB"), 2)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 270, 90, dcolor("RGB"), 5)
    add_arc(seed_img("RGB", 16, 12), "plain", bb_frac, 0, 180, dcolor("RGB"), 1)
    add_arc(seed_img("RGB", 16, 12), "plain", bb_neg, 0, 270, dcolor("RGB"), 1)
    add_arc(seed_img("RGBA", 16, 12), "plain", bb, 0, 180, dcolor("RGBA", n=4), 1)
    add_arc(seed_img("RGBA", 16, 12), "plain", bb, 90, 360, dcolor("RGBA", n=4), 3)
    add_arc(seed_img("RGB", 16, 12), "RGBA", bb, 0, 120, dcolor("RGB", "RGBA", alpha=128), 1)
    add_arc(seed_img("RGB", 16, 12), "RGBA", bb, 200, 60, dcolor("RGB", "RGBA", alpha=64), 3)
    add_arc(seed_img("RGBA", 16, 12), "RGBA", bb, 30, 150, dcolor("RGBA", "RGBA", n=4), 1)
    add_arc(seed_img("RGB", 16, 12), "plain", bb, 720, 810, dcolor("RGB"), 1)
    add_arc(seed_img("L", 16, 12), "RGBA", bb, 0, 90, dcolor("L"), 1, expect_err="ValueError")
    add_arc(seed_img("RGB", 16, 12), "plain", [12, 2, 3, 9], 0, 90, dcolor("RGB"), 1, expect_err="ValueError")

    # polygon
    for mode in MODES:
        ncomp = 4 if mode == "RGBA" else 3
        add_polygon(seed_img(mode, 16, 12), "plain", tri, dcolor(mode, n=ncomp), None, 1)
        add_polygon(seed_img(mode, 16, 12), "plain", tri, None, dcolor(mode, n=ncomp), 1)
        add_polygon(seed_img(mode, 16, 12), "plain", tri, dcolor(mode, n=ncomp), dcolor(mode, n=ncomp), 1)
    add_polygon(seed_img("RGB", 16, 12), "plain", concave, dcolor("RGB"), None, 1)
    add_polygon(seed_img("RGB", 16, 12), "plain", concave, dcolor("RGB"), dcolor("RGB"), 1)
    add_polygon(seed_img("RGB", 16, 12), "plain", tri, dcolor("RGB"), dcolor("RGB"), 2)
    add_polygon(seed_img("RGB", 16, 12), "plain", tri, None, dcolor("RGB"), 3)
    add_polygon(seed_img("RGB", 16, 12), "plain", tri, dcolor("RGB"), dcolor("RGB"), 5)
    add_polygon(seed_img("RGB", 16, 12), "plain", tri, dcolor("RGB"), dcolor("RGB"), 0)
    add_polygon(seed_img("RGB", 16, 12), "plain", pts_frac, dcolor("RGB"), dcolor("RGB"), 1)
    add_polygon(seed_img("RGB", 16, 12), "plain", pts_neg, dcolor("RGB"), dcolor("RGB"), 2)
    c = dcolor("RGB")
    add_polygon(seed_img("RGB", 16, 12), "plain", square, c, c, 2)
    add_polygon(seed_img("RGB", 16, 12), "RGBA", concave, dcolor("RGB", "RGBA", alpha=128), None, 1)
    add_polygon(seed_img("RGB", 16, 12), "RGBA", tri, None, dcolor("RGB", "RGBA", alpha=64), 2)
    add_polygon(seed_img("RGBA", 16, 12), "RGBA", tri, dcolor("RGBA", "RGBA", n=4), dcolor("RGBA", "RGBA", n=4), 2)
    add_polygon(seed_img("RGB", 16, 12), "RGBA", tri, dcolor("RGB", "RGBA", alpha=200), dcolor("RGB", "RGBA", alpha=90), 3)
    add_polygon(seed_img("L", 16, 12), "plain", pts_oob, dcolor("L"), dcolor("L"), 1)
    add_polygon(seed_img("RGB", 16, 12), "plain", tri, None, None, 1)
    add_polygon(seed_img("L", 16, 12), "RGBA", tri, dcolor("L"), None, 1, expect_err="ValueError")

    return rec.cases


# ------------------------------------------------------------------ kiem tra du lieu

def check_bytes_arg(value, where):
    assert isinstance(value, str) and len(value) % 2 == 0, f"hex le hoac khong phai chuoi: {where}"
    assert value == value.lower(), f"hex phai chu thuong: {where}"
    try:
        bytes.fromhex(value)
    except ValueError as e:
        raise AssertionError(f"hex khong hop le: {where}") from e


def check_input_desc(desc, where):
    assert isinstance(desc, dict), f"descriptor vao khong phai dict: {where}"
    keys = set(desc)
    allowed = {"w", "h", "mode", "seed", "fill", "spots"}
    assert keys <= allowed and {"w", "h", "mode"} <= keys, f"descriptor vao sai khoa: {where} {keys}"
    assert ("seed" in desc) != ("fill" in desc) or ("spots" in desc and ("seed" in desc or "fill" in desc))
    assert "seed" in desc or "fill" in desc, f"thieu seed/fill: {where}"
    mode = desc["mode"]
    assert mode in CHANNELS, f"mode vao sai: {where} {mode}"
    ch = CHANNELS[mode]
    w, h = desc["w"], desc["h"]
    assert isinstance(w, int) and isinstance(h, int) and w >= 0 and h >= 0, f"kich thuoc sai: {where}"
    if "seed" in desc:
        seed = desc["seed"]
        assert isinstance(seed, int) and 0 <= seed <= 0xFFFFFFFF, f"seed sai: {where}"
    else:
        fill = desc["fill"]
        assert isinstance(fill, list) and len(fill) == ch, f"fill sai do dai: {where}"
        assert all(isinstance(v, int) and 0 <= v <= 255 for v in fill), f"fill sai gia tri: {where}"
    for spot in desc.get("spots", []):
        assert isinstance(spot, list) and len(spot) == 3, f"spot sai: {where}"
        x, y, val = spot
        assert isinstance(x, int) and isinstance(y, int), f"toa do spot sai: {where}"
        assert isinstance(val, list) and len(val) == ch, f"spot sai kenh: {where}"
        assert all(isinstance(v, int) and 0 <= v <= 255 for v in val), f"spot sai gia tri: {where}"


def check_output_desc(desc, where):
    assert isinstance(desc, dict), f"descriptor ra khong phai dict: {where}"
    keys = list(desc)
    assert keys[:3] == ["mode", "size", "sha256"], f"thu tu khoa ra sai: {where} {keys}"
    if "lossy" in keys:
        assert keys[3] == "lossy", f"lossy sai vi tri: {where} {keys}"
    assert keys[-1] == ("pixels" if "pixels" in keys else "sha256"), f"khoa ra la: {where} {keys}"
    mode = desc["mode"]
    assert mode in CHANNELS, f"mode ra sai: {where} {mode}"
    size = desc["size"]
    assert isinstance(size, list) and len(size) == 2, f"size ra sai: {where}"
    w, h = size
    assert isinstance(w, int) and isinstance(h, int) and w >= 0 and h >= 0, f"size ra am: {where}"
    sha = desc["sha256"]
    assert isinstance(sha, str) and len(sha) == 64 and sha == sha.lower(), f"sha256 sai: {where}"
    try:
        bytes.fromhex(sha)
    except ValueError as e:
        raise AssertionError(f"sha256 khong phai hex: {where}") from e
    lossy = desc.get("lossy", False)
    assert isinstance(lossy, bool)
    area = w * h
    if lossy:
        assert desc.get("lossy") is True
    must_pixels = lossy or area < 1024
    if must_pixels:
        assert "pixels" in desc, f"thieu pixels: {where}"
    else:
        assert "pixels" not in desc, f"thua pixels: {where}"
    if "pixels" in desc:
        pixels = desc["pixels"]
        try:
            raw = bytes.fromhex(pixels)
        except ValueError as e:
            raise AssertionError(f"pixels khong phai hex: {where}") from e
        assert pixels == pixels.lower(), f"pixels phai chu thuong: {where}"
        assert len(raw) == area * CHANNELS[mode], f"pixels sai do dai: {where}"
        assert hashlib.sha256(raw).hexdigest() == sha, f"sha256 khong khop pixels: {where}"


def check_args(args, where):
    assert isinstance(args, list), f"args khong phai list: {where}"
    for i, a in enumerate(args):
        loc = f"{where}.args[{i}]"
        if isinstance(a, dict):
            if "$b" in a:
                assert list(a) == ["$b"], f"obj $b co khoa la: {loc}"
                check_bytes_arg(a["$b"], loc)
            else:
                check_input_desc(a, loc)
        elif isinstance(a, list):
            # co the la box/toa do, danh sach band desc, hoac list mau int
            for j, v in enumerate(a):
                if isinstance(v, dict):
                    if "$b" in v:
                        assert list(v) == ["$b"]
                        check_bytes_arg(v["$b"], f"{loc}[{j}]")
                    else:
                        check_input_desc(v, f"{loc}[{j}]")
                elif isinstance(v, list):
                    check_args([v], f"{loc}[{j}]")


def validate_cases(cases) -> None:
    assert isinstance(cases, list) and cases, "khong co mau"
    seen_fns = set()
    for idx, case in enumerate(cases):
        where = f"dong {idx + 1}"
        keys = list(case)
        assert keys in (["fn", "args", "out"], ["fn", "args", "err"]), f"{where}: khoa sai {keys}"
        fn = case["fn"]
        assert isinstance(fn, str) and fn, f"{where}: fn sai"
        seen_fns.add(fn)
        args = case["args"]
        check_args(args, where)
        if "err" in case:
            assert isinstance(case["err"], str) and case["err"], f"{where}: err sai"
            continue
        out = case["out"]
        if fn == "split":
            assert isinstance(out, list) and out, f"{where}: split out phai la list"
            for j, o in enumerate(out):
                check_output_desc(o, f"{where}.out[{j}]")
        elif fn == "getbbox":
            assert out is None or (isinstance(out, list) and len(out) == 4 and all(isinstance(v, int) for v in out)), f"{where}: getbbox out sai"
        elif fn == "decode_exif":
            assert isinstance(out, dict) and list(out) == ["image", "orientation"], f"{where}: decode_exif out sai"
            check_output_desc(out["image"], f"{where}.out.image")
            assert out["orientation"] is None or (isinstance(out["orientation"], int) and 1 <= out["orientation"] <= 8), f"{where}: orientation sai"
        elif fn == "decode_gif":
            assert isinstance(out, dict) and list(out) == ["frames"] and isinstance(out["frames"], list), f"{where}: decode_gif out sai"
            for j, f in enumerate(out["frames"]):
                assert isinstance(f, dict) and list(f) == ["image", "duration_ms"], f"{where}: frame sai"
                check_output_desc(f["image"], f"{where}.out.frames[{j}].image")
                assert isinstance(f["duration_ms"], int) and f["duration_ms"] >= 0, f"{where}: duration sai"
        else:
            check_output_desc(out, f"{where}.out")
    assert len(seen_fns) >= 25, f"qua it fn: {sorted(seen_fns)}"


# ------------------------------------------------------------------ ghi file + main

def write_jsonl(cases, path: str) -> None:
    lines = [
        json.dumps(c, separators=(",", ":"), ensure_ascii=False, allow_nan=False)
        for c in cases
    ]
    text = "\n".join(lines) + "\n"
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def print_counts(cases) -> None:
    counts = {}
    for c in cases:
        counts[c["fn"]] = counts.get(c["fn"], 0) + 1
    for fn in sorted(counts):
        print(f"{fn}\t{counts[fn]}")
    print(f"total\t{len(cases)}")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description="Ghi mau parity Pillow cho astryx-render.")
    parser.add_argument("--seed", type=int, default=1, help="seed goc (mac dinh 1)")
    parser.add_argument("--out", required=True, help="duong dan file JSONL dau ra")
    ns = parser.parse_args(argv)
    cases = make_cases(ns.seed)
    validate_cases(cases)
    if len(cases) < 900:
        raise SystemExit(f"qua it mau: {len(cases)} < 900")
    write_jsonl(cases, ns.out)
    print_counts(cases)
    return 0


if __name__ == "__main__":
    sys.exit(main())
