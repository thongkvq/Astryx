"""Tao anh card ROG Astral RTX 5080 cho giao dien Astryx tu anh goc trong assets/gpu/astral/.

Cach chay (tu thu muc goc du an):
    python3 tools/make_astral_assets.py
"""

import json
import os
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC_DIR = os.path.join(ROOT, "assets", "gpu", "astral")
GPU_DIR = os.path.join(ROOT, "assets", "gpu")
SIDE_HD_PATH = os.path.join(ROOT, "assets", "gpu_side_hd.png")
VIEWS_JSON_PATH = os.path.join(GPU_DIR, "views.json")
# Goc nao lay tu anh goc nao: goc "side" (trang chu + tab card) dung anh nghieng 3/4 cho dep
SOURCES = {"front": "front.png", "side": "angle.png", "back": "back.png"}


def make_cropped_asset(src_path, dst_path, target_width, pad=4):
    """Cat theo alpha bbox, them le trong suot nho, resize ve target_width (giu ti le)."""
    with Image.open(src_path) as im:
        rgba = im.convert("RGBA")
        bbox = rgba.getbbox()
        if bbox is None:
            raise ValueError(f"Anh trong suot hoan toan: {src_path}")
        cropped = rgba.crop(bbox)

    inner_w = target_width - 2 * pad
    if inner_w <= 0:
        raise ValueError(f"target_width={target_width} qua nho so voi pad={pad}")
    scale = inner_w / float(cropped.width)
    inner_h = max(1, int(round(cropped.height * scale)))
    resized = cropped.resize((inner_w, inner_h), Image.LANCZOS)

    out_w = target_width
    out_h = inner_h + 2 * pad
    canvas = Image.new("RGBA", (out_w, out_h), (0, 0, 0, 0))
    canvas.paste(resized, (pad, pad))

    os.makedirs(os.path.dirname(dst_path), exist_ok=True)
    canvas.save(dst_path, format="PNG", optimize=True)
    return (out_w, out_h)


def main():
    views_meta = {}
    for view in ("front", "side", "back"):
        src = os.path.join(SRC_DIR, SOURCES[view])
        dst = os.path.join(GPU_DIR, f"view_{view}.png")
        w, h = make_cropped_asset(src, dst, target_width=1100, pad=4)
        # offset/scale chi dung cho mask vung LED kieu AORUS -> dat gia tri trung tinh
        views_meta[view] = {
            "offset": [0, 0],
            "scale": 1.0,
            "size": [w, h],
        }
        print(f"view_{view}.png: {w}x{h}")

    hd_w, hd_h = make_cropped_asset(
        os.path.join(SRC_DIR, SOURCES["side"]),
        SIDE_HD_PATH,
        target_width=1905,
        pad=4,
    )
    print(f"gpu_side_hd.png: {hd_w}x{hd_h}")

    with open(VIEWS_JSON_PATH, "w", encoding="utf-8") as f:
        json.dump(views_meta, f, indent=2)
        f.write("\n")
    print(f"Updated {VIEWS_JSON_PATH}")


if __name__ == "__main__":
    main()
