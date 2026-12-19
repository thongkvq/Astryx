"""Ve bo nhan dien Astryx: icon ngoi sao tinh the bang (Glacial x Astral, diem nhan do ROG).

Sinh ra (chay tu thu muc repo):  python tools/make_astryx_brand.py
  assets/app_icon.png|.ico          ban cho nen TOI (bang sang mau)
  assets/app_icon_light.png|.ico    ban cho nen SANG (xanh dam)
  installer_assets/small_{dark,light}_{55,110,165}.png
  installer_assets/wizard_{dark,light}_{202,336,430,534}.png
"""
import io
import math
import os
import random
import struct

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FONT = os.path.join(ROOT, "assets", "fonts", "ChakraPetch-Bold.ttf")
FONT_SEMI = os.path.join(ROOT, "assets", "fonts", "ChakraPetch-SemiBold.ttf")
ROG_RED = (255, 10, 43)

# Mau mat cat (2 mat moi canh sao: sang / toi) cho tung ban
PALETTE = {
    "dark": {   # icon dat tren nen toi -> bang sang
        "lit": [(246, 251, 255), (214, 236, 255), (188, 224, 255), (226, 243, 255)],
        "shade": [(122, 182, 236), (86, 150, 214), (64, 122, 196), (104, 166, 226)],
        "minor": (92, 140, 205, 235),
        "rim": (255, 255, 255, 150),
    },
    "light": {  # icon dat tren nen sang -> xanh thep dam
        "lit": [(86, 160, 230), (60, 134, 210), (46, 112, 190), (72, 146, 220)],
        "shade": [(26, 72, 140), (18, 56, 118), (14, 44, 98), (22, 64, 130)],
        "minor": (40, 84, 150, 235),
        "rim": (255, 255, 255, 120),
    },
}


def _pt(cx, cy, r, ang):
    a = math.radians(ang)
    return (cx + r * math.cos(a), cy - r * math.sin(a))


def draw_star(size, variant, simple=False):
    """Ngoi sao 4 canh chinh (doc dai hon ngang) + 4 canh phu cheo; moi canh 2 mat cat; loi do."""
    ss = 4
    S = size * ss
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    pal = PALETTE[variant]
    cx = cy = S / 2
    # do dai canh: tren/duoi dai, trai/phai ngan hon chut -> dang sao bang
    main = [(90, 0.47), (0, 0.40), (270, 0.47), (180, 0.40)]
    waist = 0.105 if not simple else 0.14
    if not simple:
        for ang in (45, 135, 225, 315):           # canh phu cheo (nam sau)
            tip = _pt(cx, cy, S * 0.27, ang)
            l = _pt(cx, cy, S * 0.07, ang + 45)
            r = _pt(cx, cy, S * 0.07, ang - 45)
            d.polygon([tip, l, (cx, cy), r], fill=pal["minor"])
    for i, (ang, length) in enumerate(main):
        tip = _pt(cx, cy, S * length, ang)
        wl = _pt(cx, cy, S * waist, ang + 45)
        wr = _pt(cx, cy, S * waist, ang - 45)
        d.polygon([(cx, cy), wl, tip], fill=pal["lit"][i])     # mat sang (nguoc chieu kim)
        d.polygon([(cx, cy), tip, wr], fill=pal["shade"][i])   # mat toi
        if not simple:                                          # duong song ganh giua 2 mat
            d.line([(cx, cy), tip], fill=pal["rim"], width=max(1, S // 340))
    # loi kim cuong do ROG + quang
    core = S * (0.085 if not simple else 0.12)
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(glow).ellipse([cx - core * 1.25, cy - core * 1.25, cx + core * 1.25, cy + core * 1.25],
                                 fill=ROG_RED + (120,))
    glow = glow.filter(ImageFilter.GaussianBlur(S * 0.022))
    im = Image.alpha_composite(im, glow)
    d = ImageDraw.Draw(im)
    dia = [(cx, cy - core), (cx + core * 0.8, cy), (cx, cy + core), (cx - core * 0.8, cy)]
    d.polygon(dia, fill=ROG_RED)
    d.polygon([(cx, cy - core), (cx - core * 0.8, cy), (cx, cy)], fill=(255, 92, 110))  # mat sang cua loi
    return im.resize((size, size), Image.LANCZOS)


def write_ico(path, variant):
    """ICO chua PNG tung co (co nho ve ban don gian de ro net)."""
    sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
    blobs = []
    for s in sizes:
        img = draw_star(s, variant, simple=s <= 24)
        b = io.BytesIO()
        img.save(b, "PNG")
        blobs.append((s, b.getvalue()))
    head = struct.pack("<HHH", 0, 1, len(blobs))
    off = 6 + 16 * len(blobs)
    dirs, data = b"", b""
    for s, blob in blobs:
        dirs += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(blob), off + len(data))
        data += blob
    with open(path, "wb") as f:
        f.write(head + dirs + data)


def _spaced(draw, xy, text, font, fill, spacing):
    x, y = xy
    for ch in text:
        draw.text((x, y), ch, font=font, fill=fill)
        x += draw.textlength(ch, font=font) + spacing
    return x


def wizard(w, h, variant):
    """Anh doc ben trai bo cai: nen toi/sang, sao bang, chu ASTRYX gian cach, bau troi sao."""
    dark = variant == "dark"
    bg = (11, 13, 18) if dark else (236, 238, 242)
    im = Image.new("RGB", (w, h), bg)
    # quang mau: do ROG goc tren trai, xanh bang giua phai
    glow = Image.new("RGB", (w, h), bg)
    g = ImageDraw.Draw(glow)
    g.ellipse([-w * 0.5, -h * 0.18, w * 0.7, h * 0.32], fill=(70, 12, 24) if dark else (250, 214, 220))
    g.ellipse([w * 0.35, h * 0.38, w * 1.5, h * 0.95], fill=(14, 40, 70) if dark else (208, 228, 248))
    glow = glow.filter(ImageFilter.GaussianBlur(w * 0.28))
    im = Image.blend(im, glow, 0.85)
    d = ImageDraw.Draw(im)
    # bau troi sao (co dinh hat giong -> anh giong nhau giua cac co)
    rnd = random.Random(7)
    for _ in range(int(w * h / 1400)):
        x, y = rnd.random() * w, h * (0.42 + rnd.random() * 0.58)
        r = rnd.choice((0.6, 0.8, 1.0, 1.4)) * w / 336
        a = rnd.randint(60, 200)
        col = (200, 225, 255) if dark else (60, 90, 140)
        d.ellipse([x - r, y - r, x + r, y + r], fill=tuple(int(bg[i] + (col[i] - bg[i]) * a / 255) for i in range(3)))
    # sao lon mo phia duoi (Astral)
    big = draw_star(int(w * 0.9), variant).copy()
    alpha = big.getchannel("A").point(lambda v: int(v * (0.16 if dark else 0.12)))
    big.putalpha(alpha)
    im.paste(big, (int(w * 0.32), int(h * 0.55)), big)
    # icon + chu
    ic = draw_star(int(w * 0.26), variant)
    im.paste(ic, (int(w * 0.11), int(h * 0.09)), ic)
    d = ImageDraw.Draw(im)
    f1 = ImageFont.truetype(FONT, int(w * 0.165))
    f2 = ImageFont.truetype(FONT_SEMI, int(w * 0.042))
    x0, y0 = int(w * 0.12), int(h * 0.30)
    _spaced(d, (x0, y0), "ASTRYX", f1, (244, 247, 252) if dark else (17, 20, 28), int(w * 0.022))
    _spaced(d, (x0, y0 + int(w * 0.215)), "ROG HARDWARE CONTROL", f2, (214, 168, 92) if dark else (150, 104, 40), int(w * 0.012))
    yb = y0 + int(w * 0.30)
    d.rectangle([x0, yb, x0 + int(w * 0.17), yb + max(2, int(w * 0.009))], fill=ROG_RED)
    f3 = ImageFont.truetype(FONT_SEMI, int(w * 0.036))
    _spaced(d, (x0, int(h * 0.92)), "GLACIAL × ASTRAL", f3, (150, 160, 178) if dark else (100, 108, 124), int(w * 0.014))
    return im


def main():
    a = os.path.join(ROOT, "assets")
    ia = os.path.join(ROOT, "installer_assets")
    draw_star(512, "dark").save(os.path.join(a, "app_icon.png"))
    draw_star(512, "light").save(os.path.join(a, "app_icon_light.png"))
    write_ico(os.path.join(a, "app_icon.ico"), "dark")
    write_ico(os.path.join(a, "app_icon_light.ico"), "light")
    for s in (55, 110, 165):
        draw_star(s, "dark").save(os.path.join(ia, f"small_dark_{s}.png"))
        draw_star(s, "light").save(os.path.join(ia, f"small_light_{s}.png"))
    for w, h in ((202, 386), (336, 643), (430, 824), (534, 1022)):
        wizard(w, h, "dark").save(os.path.join(ia, f"wizard_dark_{w}.png"))
        wizard(w, h, "light").save(os.path.join(ia, f"wizard_light_{w}.png"))
    print("Da ve icon + anh bo cai Astryx.")


if __name__ == "__main__":
    main()
