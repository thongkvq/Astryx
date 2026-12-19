"""Sinh 6 anh nen phong cach ROG (Strix / Glacial / Astral) cho man TURZX 5.2".

Tao bang PIL + numpy, khong tai anh ngoai, khong dung logo hang:
  turzx/assets/bg/rog_strix_l.png   (1280x720)
  turzx/assets/bg/rog_strix_p.png   (720x1280)
  turzx/assets/bg/rog_glacial_l.png (1280x720)
  turzx/assets/bg/rog_glacial_p.png (720x1280)
  turzx/assets/bg/rog_astral_l.png  (1280x720)
  turzx/assets/bg/rog_astral_p.png  (720x1280)

Moi file duoc toi uu <= 400 KB.
"""

from __future__ import annotations

import math
import os
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "turzx", "assets", "bg")
MAX_BYTES = 400 * 1024


def _grid(w: int, h: int) -> tuple[np.ndarray, np.ndarray]:
    xs = np.linspace(0.0, 1.0, w, dtype=np.float32)[None, :]
    ys = np.linspace(0.0, 1.0, h, dtype=np.float32)[:, None]
    return xs, ys


def _add_radial(arr: np.ndarray, xs: np.ndarray, ys: np.ndarray, cx: float, cy: float, rx: float, ry: float, rgb: tuple[int, int, int], strength: float) -> None:
    d2 = ((xs - cx) / max(1e-4, rx)) ** 2 + ((ys - cy) / max(1e-4, ry)) ** 2
    falloff = np.exp(-d2 * 2.2) * strength
    arr[:, :, 0] += falloff * rgb[0]
    arr[:, :, 1] += falloff * rgb[1]
    arr[:, :, 2] += falloff * rgb[2]


def _apply_vignette(arr: np.ndarray, xs: np.ndarray, ys: np.ndarray, strength: float = 0.52) -> None:
    d2 = ((xs - 0.5) * 1.9) ** 2 + ((ys - 0.5) * 1.9) ** 2
    vig = 1.0 - np.clip(d2 * 0.42, 0.0, 1.0) * strength
    arr *= vig[:, :, None]


def _save_compact(img: Image.Image, path: str, max_bytes: int = MAX_BYTES) -> int:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    rgb = img.convert("RGB")
    rgb.save(path, "PNG", optimize=True, compress_level=9)
    size = os.path.getsize(path)
    if size <= max_bytes:
        return size
    # Giam nhe so muc mau truoc khi quantize de tranh banding
    for bits in (7, 6):
        q = rgb.point(lambda v, s=8 - bits: (v >> s) << s)
        q.save(path, "PNG", optimize=True, compress_level=9)
        size = os.path.getsize(path)
        if size <= max_bytes:
            return size
    # Fallback palette 256 mau
    pal = rgb.quantize(colors=256, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)
    pal.save(path, "PNG", optimize=True, compress_level=9)
    return os.path.getsize(path)


def make_strix(w: int, h: int) -> Image.Image:
    """Den sau #0A0A0D, vet chem do cheo, soc manh 45 do, vignette."""
    xs, ys = _grid(w, h)
    arr = np.zeros((h, w, 3), dtype=np.float32)
    arr[:, :, 0] = 10.0
    arr[:, :, 1] = 10.0
    arr[:, :, 2] = 13.0

    # Anh do ambient o 2 goc cheo
    _add_radial(arr, xs, ys, 0.14, 0.12, 0.48, 0.46, (255, 10, 43), 0.24)
    _add_radial(arr, xs, ys, 0.88, 0.86, 0.50, 0.46, (227, 0, 25), 0.20)
    _add_radial(arr, xs, ys, 0.78, 0.16, 0.36, 0.36, (120, 126, 148), 0.06)

    # Vet chem do cheo (cyber slash)
    u = xs * 0.82 + ys * 0.58
    slash1 = np.exp(-((u - 0.62) / 0.045) ** 2) * 0.28
    slash2 = np.exp(-((u - 0.665) / 0.012) ** 2) * 0.45
    slash3 = np.exp(-((u - 0.34) / 0.025) ** 2) * 0.10
    arr[:, :, 0] += (slash1 + slash2) * 255.0 + slash3 * 210.0
    arr[:, :, 1] += slash2 * 26.0 + slash1 * 10.0
    arr[:, :, 2] += slash2 * 52.0 + slash1 * 34.0

    # Soc cheo 45 do manh kieu ROG
    ix = np.arange(w, dtype=np.int32)[None, :]
    iy = np.arange(h, dtype=np.int32)[:, None]
    stripe = ((ix + iy) % 16) < 2
    arr[stripe, 0] += 5.0
    arr[stripe, 1] += 3.0
    arr[stripe, 2] += 4.5

    _apply_vignette(arr, xs, ys, 0.56)
    base = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGB").convert("RGBA")

    # Cac duong chem sac + vach ky thuat
    ov = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov, "RGBA")
    # Dai chem manh
    d.polygon(
        [(int(w * 0.68), 0), (int(w * 0.72), 0), (int(w * 0.30), h), (int(w * 0.26), h)],
        fill=(255, 10, 43, 22),
    )
    d.line([(int(w * 0.725), 0), (int(w * 0.305), h)], fill=(255, 16, 48, 95), width=2)
    d.line([(int(w * 0.675), 0), (int(w * 0.255), h)], fill=(255, 16, 48, 42), width=1)
    # Vach ky thuat goc
    for k in range(5):
        off = k * 14
        d.line([(12 + off, 12), (24 + off, 0)], fill=(255, 10, 43, 65), width=2)
        d.line([(w - 12 - off, h - 12), (w - 24 - off, h)], fill=(255, 10, 43, 55), width=2)

    glow = ov.filter(ImageFilter.GaussianBlur(radius=6))
    base.alpha_composite(glow)
    base.alpha_composite(ov)
    return base.convert("RGB")


def make_glacial(w: int, h: int) -> Image.Image:
    """Xanh den #0C1218, van bang tinh the nhat, anh xanh bang #3FB6E8, chut do ROG."""
    xs, ys = _grid(w, h)
    arr = np.zeros((h, w, 3), dtype=np.float32)
    arr[:, :, 0] = 10.0 + ys * 4.0
    arr[:, :, 1] = 17.0 + ys * 6.0
    arr[:, :, 2] = 24.0 + ys * 9.0

    # Anh xanh bang & chut do ROG mo o goc duoi
    _add_radial(arr, xs, ys, 0.14, 0.14, 0.56, 0.50, (63, 182, 232), 0.25)
    _add_radial(arr, xs, ys, 0.86, 0.28, 0.48, 0.46, (98, 206, 250), 0.17)
    _add_radial(arr, xs, ys, 0.18, 0.88, 0.44, 0.38, (227, 0, 25), 0.08)

    # Van xien 120 do nhat kieu kinh bang
    ix = np.arange(w, dtype=np.int32)[None, :]
    iy = np.arange(h, dtype=np.int32)[:, None]
    frost = ((ix + iy * 2) % 34) == 0
    arr[frost, 0] += 8.0
    arr[frost, 1] += 14.0
    arr[frost, 2] += 18.0

    _apply_vignette(arr, xs, ys, 0.48)
    base = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGB").convert("RGBA")

    # Tinh the / mat cat bang hinh da giac mo
    ov = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov, "RGBA")
    shards = [
        ([(0.0, 0.0), (0.34, 0.0), (0.18, 0.34), (0.0, 0.24)], (150, 220, 255, 16)),
        ([(0.24, 0.0), (0.52, 0.0), (0.38, 0.22), (0.18, 0.34)], (90, 195, 242, 11)),
        ([(0.66, 0.0), (1.0, 0.0), (1.0, 0.32), (0.78, 0.22)], (160, 228, 255, 14)),
        ([(0.72, 0.56), (1.0, 0.42), (1.0, 1.0), (0.62, 1.0)], (63, 182, 232, 14)),
        ([(0.0, 0.64), (0.26, 0.76), (0.36, 1.0), (0.0, 1.0)], (110, 200, 240, 11)),
        ([(0.42, 0.30), (0.62, 0.18), (0.76, 0.44), (0.50, 0.56)], (180, 232, 255, 8)),
    ]
    for pts_norm, col in shards:
        pts = [(int(px * w), int(py * h)) for px, py in pts_norm]
        d.polygon(pts, fill=col, outline=(165, 224, 252, 26))

    # Tia sang tinh the cheo
    d.line([(int(w * 0.12), 0), (int(w * 0.48), h)], fill=(154, 220, 252, 34), width=1)
    d.line([(int(w * 0.84), 0), (int(w * 0.54), h)], fill=(154, 220, 252, 28), width=1)
    d.line([(0, int(h * 0.26)), (w, int(h * 0.14))], fill=(185, 234, 255, 22), width=1)

    soft = ov.filter(ImageFilter.GaussianBlur(radius=4))
    base.alpha_composite(soft)
    base.alpha_composite(ov)
    return base.convert("RGB")


def make_astral(w: int, h: int) -> Image.Image:
    """Than chi #0D0E11 xuoc ngang kim loai, vet lang kinh cheo mo do->tim->xanh."""
    xs, ys = _grid(w, h)
    arr = np.zeros((h, w, 3), dtype=np.float32)
    arr[:, :, 0] = 13.0 + (1.0 - ys) * 6.0
    arr[:, :, 1] = 14.0 + (1.0 - ys) * 6.5
    arr[:, :, 2] = 17.0 + (1.0 - ys) * 8.0

    # Kim loai xuoc ngang (deterministic, nhe nhang nen PNG nen rat gon)
    iy = np.arange(h, dtype=np.float32)[:, None]
    brushed = (
        np.sin(iy * 1.7) * 2.2
        + np.sin(iy * 4.3 + 0.8) * 1.4
        + np.sin(iy * 11.1 + 2.1) * 0.9
    )
    arr[:, :, 0] += brushed
    arr[:, :, 1] += brushed * 1.03
    arr[:, :, 2] += brushed * 1.10

    # Vet lang kinh cheo mo: #FF0A2B -> #8A2BE2 -> #00B4FF
    u = xs * 0.72 + ys * 0.55
    beam_r = np.exp(-((u - 0.48) / 0.095) ** 2) * 0.22
    beam_p = np.exp(-((u - 0.62) / 0.105) ** 2) * 0.24
    beam_b = np.exp(-((u - 0.76) / 0.095) ** 2) * 0.22
    arr[:, :, 0] += beam_r * 255.0 + beam_p * 138.0 + beam_b * 0.0
    arr[:, :, 1] += beam_r * 10.0 + beam_p * 43.0 + beam_b * 180.0
    arr[:, :, 2] += beam_r * 43.0 + beam_p * 226.0 + beam_b * 255.0

    # Anh trang bac manh doc vien tren
    _add_radial(arr, xs, ys, 0.50, 0.05, 0.65, 0.22, (215, 224, 240), 0.09)

    _apply_vignette(arr, xs, ys, 0.54)
    base = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGB").convert("RGBA")

    # Duong canh kim loai bac + tia lang kinh manh
    ov = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov, "RGBA")
    d.line([(int(w * 0.58), 0), (int(w * 0.22), h)], fill=(255, 10, 43, 46), width=2)
    d.line([(int(w * 0.68), 0), (int(w * 0.32), h)], fill=(138, 43, 226, 54), width=2)
    d.line([(int(w * 0.78), 0), (int(w * 0.42), h)], fill=(0, 180, 255, 48), width=2)
    # Vien vat nho 2 goc
    d.line([(0, int(h * 0.08)), (int(w * 0.06), 0)], fill=(210, 218, 232, 48), width=1)
    d.line([(w, int(h * 0.92)), (int(w * 0.94), h)], fill=(210, 218, 232, 48), width=1)

    glow = ov.filter(ImageFilter.GaussianBlur(radius=8))
    base.alpha_composite(glow)
    base.alpha_composite(ov)
    return base.convert("RGB")


def generate_all(out_dir: str = OUT_DIR) -> list[tuple[str, int]]:
    specs = [
        ("rog_strix_l.png", make_strix, (1280, 720)),
        ("rog_strix_p.png", make_strix, (720, 1280)),
        ("rog_glacial_l.png", make_glacial, (1280, 720)),
        ("rog_glacial_p.png", make_glacial, (720, 1280)),
        ("rog_astral_l.png", make_astral, (1280, 720)),
        ("rog_astral_p.png", make_astral, (720, 1280)),
    ]
    results: list[tuple[str, int]] = []
    for fname, fn, (w, h) in specs:
        path = os.path.join(out_dir, fname)
        img = fn(w, h)
        sz = _save_compact(img, path)
        results.append((path, sz))
    return results


def main() -> int:
    rows = generate_all()
    ok = True
    for path, sz in rows:
        rel = os.path.relpath(path, ROOT)
        flag = "OK" if sz <= MAX_BYTES else "OVER"
        if sz > MAX_BYTES:
            ok = False
        print(f"{rel}: {sz / 1024:.1f} KB ({sz} bytes) [{flag}]")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
