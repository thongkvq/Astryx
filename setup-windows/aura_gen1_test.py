"""Thu gia thuyet "bo Aura dang o Gen2 nen bo qua lenh" (xem .delegate/aura-debug.md).
1) Hoi bang kenh hieu ung (0x31/0xB1) nhu OpenRGB.  2) Gui SetGen1 (EC 52 53 00 01).
3) Direct tung kenh 0..4 moi kenh 1 mau, 4 s.  4) Static trang moi slot (mask FFFF), de nguyen.
KHONG gui 0x3F 55 -> khong ghi flash; khoi dong lai may la ve mac dinh.
  python -I aura_gen1_test.py [thu muc GLACIS]   (mac dinh C:\\GLACIS)
"""
import os, sys, time

sys.stdout.reconfigure(encoding="utf-8")
APP = sys.argv[1] if len(sys.argv) > 1 else r"C:\GLACIS"
sys.path.insert(0, APP)
import aura_mb as A  # noqa: E402


def ts():
    return time.strftime("%H:%M:%S")


def read_report(a, timeout_ms):
    end = time.monotonic() + timeout_ms / 1000.0
    while time.monotonic() < end:
        r = a.h.read(65, 50)
        if r:
            r = list(r)
            return r if r[0] == 0xEC else [0xEC] + r
    return None


def drain(a, ms=60):
    end = time.monotonic() + ms / 1000.0
    while time.monotonic() < end:
        a.h.read(65, 20)


def hexs(r, n=16):
    return " ".join(f"{b:02X}" for b in r[:n]) if r else "KHONG CO REPLY"


for d in A.AuraMainboard.candidates():
    print("HID", f'{d["product_id"]:04X}', f'usage={d.get("usage_page", 0):04X}:{d.get("usage", 0):04X}',
          f'if={d.get("interface_number")}', d.get("product_string"))

a = A.AuraMainboard()
a.open()
print(f"FW {a.fw}  n_argb {a.n_argb}  mb_leds {a.mb_leds}")
try:
    # 1) Bang kenh hieu ung, giong OpenRGB ReadChannelInfo
    entries = []
    for ch in range(16):
        drain(a, 40)
        a._write([0x31, ch])
        a._write([0xB1])
        r = read_report(a, 500)
        print(f"CHINFO {ch:2}: {hexs(r)}")
        if not r or len(r) < 6 or r[1] != 0x31 or r[2] != ch or r[3] == 0:
            break
        kind = {0x10: "fixed", 0x20: "ARGB"}.get(r[3] & 0xF0, "?")
        entries.append((ch, r[3], r[5]))
        print(f"          -> kenh hieu ung {ch}: {kind} header {r[3] & 0x0F}, toi da {r[5]} LED")

    # 2) SetGen1 roi bat Direct cho moi kenh hieu ung
    drain(a, 60)
    a._write([0x52, 0x53, 0x00, 0x01])
    print(f"SETGEN1 reply: {hexs(read_report(a, 200))}")
    drain(a, 40)
    time.sleep(0.05)
    effs = sorted({c for c, _, _ in entries} | set(range(8)))
    for e in effs:
        a._write([0x35, e, 0x00, 0x00, A.MODE_DIRECT])

    print(f"{ts()}  cho 8 s de nhin vao thung may...", flush=True)
    time.sleep(8)

    # 3) Direct tung kenh
    colors = [("DO", (255, 0, 0)), ("XANH LA", (0, 255, 0)), ("XANH DUONG", (0, 0, 255)),
              ("VANG", (255, 200, 0)), ("TIM", (200, 0, 255))]
    for dc, (name, col) in enumerate(colors):
        print(f"{ts()}  DIRECT kenh {dc}: {name} (4 s)", flush=True)
        t0 = time.monotonic()
        while time.monotonic() - t0 < 4.0:
            a.direct(dc, [col] * 120)
            time.sleep(0.05)
        a.direct(dc, [(0, 0, 0)] * 120)
        time.sleep(0.3)

    # 4) Static trang moi slot 0..15, de nguyen sau khi ket thuc (khong commit)
    a._write([0x36, 0xFF, 0xFF, 0x00] + [255, 255, 255] * 16)
    for e in effs:
        a._write([0x35, e, 0x00, 0x00, 0x01])
    print(f"{ts()}  STATIC trang moi kenh - giu nguyen", flush=True)
finally:
    a.close()
