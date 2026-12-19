"""Astryx v2.3.2 - to mau den LED tren hinh card RTX 5090 theo cai dat LED that.

- Dai LED / chu AORUS / vong quat tren anh goc (nhieu mau) duoc doi sang mau cua vung tuong ung.
- Vung tat -> ve mau bac (khong sang). Kieu nhieu mau (Color Cycle, Wave...) -> giu anh goc.
- Mat sau: khung xam duoc nang len trang cho giong tam duoi (dung mau card that).
Chi dung numpy + Pillow.
"""
import colorsys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

# Kieu hieu ung nhieu mau: giu nguyen anh goc
MULTI_MODES = {"Color Cycle", "Wave", "Gradient", "Dazzle"}

# Khung man Edge View tren anh mat canh (app dan man that de len -> khong to)
SIDE_LCD_BOX = (1536, 224, 1762, 345)
# Tam AORUS tren backplate (anh mat sau 1100x604)
BACK_BADGE_BOX = (592, 135, 765, 310)
BACK_LETTERS_BOX = (638, 150, 712, 232)


def _blur(arr01, r):
    im = Image.fromarray((np.clip(arr01, 0, 1) * 255 + 0.5).astype(np.uint8), "L")
    return np.asarray(im.filter(ImageFilter.GaussianBlur(r))).astype(np.float32) / 255.0


def _hsv(rgb):
    mx = rgb.max(-1)
    mn = rgb.min(-1)
    d = np.maximum(mx - mn, 1e-6)
    s = np.where(mx > 0, (mx - mn) / np.maximum(mx, 1e-6), 0.0)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    h = np.where(mx == r, ((g - b) / d) % 6, np.where(mx == g, (b - r) / d + 2, (r - g) / d + 4)) * 60.0
    return h, s, mx


def _hsv2rgb(h01, s, v):
    i = (np.floor(h01 * 6) % 6).astype(int)
    f = h01 * 6 - np.floor(h01 * 6)
    p, q, t = v * (1 - s), v * (1 - f * s), v * (1 - (1 - f) * s)
    r = np.choose(i, [v, q, p, p, t, v])
    g = np.choose(i, [t, v, v, q, p, p])
    b = np.choose(i, [p, p, t, v, v, q])
    return np.stack([r, g, b], -1)


def _to_arr(img):
    return np.asarray(img.convert("RGBA")).astype(np.float32) / 255.0


def _to_img(a):
    return Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")


def zone_masks(view, size, viewset=None, shapes=None, ellipse_pts=None):
    """{zone: mask HxW 0..1}. Zone UI: 0/1/2 quat trai/giua/phai, 3 LED canh, 4 backplate."""
    W, H = size
    yy, xx = np.mgrid[0:H, 0:W]
    if view == "side":
        sx, sy = W / 1905.0, H / 397.0
        x0, y0, x1, y1 = SIDE_LCD_BOX
        lcd = ((xx >= (x0 - 4) * sx) & (xx <= (x1 + 4) * sx) & (yy >= (y0 - 4) * sy) & (yy <= (y1 + 4) * sy))
        return {3: 1.0 - lcd.astype(np.float32)}
    if view == "back":
        sx, sy = W / 1100.0, H / 604.0
        x0, y0, x1, y1 = BACK_BADGE_BOX
        badge = ((xx >= x0 * sx) & (xx <= x1 * sx) & (yy >= y0 * sy) & (yy <= y1 * sy)).astype(np.float32)
        return {4: badge, 3: 1.0 - badge}
    out = {}
    if viewset is None or shapes is None:
        return out
    for zi, kind, data, _w in shapes.get("front", []):
        if kind != "ring":
            continue
        cx, cy, ra, rb, ang = data
        m = Image.new("L", size, 0)
        ImageDraw.Draw(m).polygon([viewset.to_img("front", *p) for p in ellipse_pts(cx, cy, ra * 1.12, rb * 1.12, ang)],
                                  fill=255)
        out[zi] = np.asarray(m).astype(np.float32) / 255.0
    return out


def back_badge_letters_only(img):
    """Tam AORUS mat sau: chi giu mau o net chu, dai sang ben canh ve mau kim loai."""
    a = _to_arr(img)
    rgb = a[..., :3]
    _h, s, _v = _hsv(rgb)
    H, W = s.shape
    yy, xx = np.mgrid[0:H, 0:W]
    sx, sy = W / 1100.0, H / 604.0
    bx0, by0, bx1, by1 = BACK_BADGE_BOX
    lx0, ly0, lx1, ly1 = BACK_LETTERS_BOX
    badge = (xx >= bx0 * sx) & (xx <= bx1 * sx) & (yy >= by0 * sy) & (yy <= by1 * sy)
    core = (xx >= lx0 * sx) & (xx <= lx1 * sx) & (yy >= ly0 * sy) & (yy <= ly1 * sy) & (s > 0.32)
    letters = _blur(core.astype(np.float32), 1.2) > 0.12
    strip = badge & ~letters & (s > 0.05)
    lum = (0.3 * rgb[..., 0] + 0.59 * rgb[..., 1] + 0.11 * rgb[..., 2]) * 0.97
    for c in range(3):
        rgb[..., c] = np.where(strip, lum, rgb[..., c])
    return _to_img(np.concatenate([rgb, a[..., 3:]], -1))


def tint(img, zones):
    """zones: [(mask, color)] color = '#rrggbb' | None (tat) | 'keep' (giu anh goc)."""
    a = _to_arr(img)
    rgb = a[..., :3]
    hue, s, v = _hsv(rgb)
    w0 = np.clip((s - 0.10) / 0.14, 0, 1) * ((hue < 15) | (hue > 75))   # bo mau vang/dong (chan PCIe...)
    out = rgb.copy()
    lum = None
    for m, col in zones:
        k = 1.0
        if isinstance(col, tuple):            # (mau, do sang 0..1): vung khong duoc chon -> sang diu
            col, k = col
        if col == "keep" and k >= 0.999:
            continue
        w = (w0 * m)[..., None]
        if lum is None:
            lum = (0.3 * rgb[..., 0] + 0.59 * rgb[..., 1] + 0.11 * rgb[..., 2]) * 0.97
        gray = np.repeat(lum[..., None], 3, -1)
        if col is None:
            new = gray
        elif col == "keep":
            new = gray * (1 - k) + rgb * k
        else:
            col = col.lstrip("#")
            r, g, b = (int(col[i:i + 2], 16) / 255.0 for i in (0, 2, 4))
            h, sc, _ = colorsys.rgb_to_hsv(r, g, b)
            new = _hsv2rgb(np.full_like(v, h), np.clip(s * 1.3, 0, 1) * sc, v)
            if k < 0.999:
                new = gray * (1 - k) + new * k
        out = out * (1 - w) + new * w
    return _to_img(np.concatenate([out, a[..., 3:]], -1))


def zone_colors(gc, temp_mode=None, temp_rgbs=None):
    """{zone UI: '#rrggbb' | None | 'keep'} tu cau hinh LED card."""
    temp_rgbs = temp_rgbs or {}
    n = 5

    def pick(mode, colors, zi):
        if mode in MULTI_MODES:
            return "keep"
        if temp_mode and mode == temp_mode:
            return temp_rgbs.get(zi) or (colors[0] if colors else "keep")
        return colors[0] if colors else "keep"

    if gc.get("rgb_sync", True):
        c = pick(gc.get("rgb_mode", "Static"), gc.get("rgb_colors") or [], 0)
        if temp_mode and gc.get("rgb_mode") == temp_mode:
            return {zi: (temp_rgbs.get(zi) or c) for zi in range(n)}
        return {zi: c for zi in range(n)}
    out = {}
    zs = gc.get("rgb_zones") or []
    for zi in range(n):
        z = zs[zi] if zi < len(zs) else {}
        out[zi] = None if z.get("off") else pick(z.get("mode", "Static"), z.get("colors") or [], zi)
    return out
