"""Thu ghi mau dai LED Astral 5080 (buoc 7). Chay astral_probe truoc (tu dong khi import):
neu buoc 0-6 khong qua thi dung, khong ghi gi. Khong ghi flash (0xAA).

  A  0-6 s : Effect Static DO          (mau 0x8160, mode 1, direct 0, apply)
  B  6-12 s: Direct XANH DUONG + apply  (mau 0x8100, direct 1, apply)
  C 12-18 s: Direct XANH LA, KHONG apply (xem Direct co can apply moi lan khong)
  D        : khoi phuc trang thai do duoc o buoc 6
"""
import os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import astral_probe as P  # chay buoc 0-6; sys.exit neu khong an toan

g, N = P.gpu, P.n
APPLY = 0x80A0


def ptr(reg):
    st, _ = P.xfer(g, True, 0x00, [(reg >> 8) & 0xFF, reg & 0xFF])
    if st != 0:
        raise RuntimeError(f"con tro 0x{reg:04X} loi {st}")


def wr(reg, val):
    ptr(reg)
    st, _ = P.xfer(g, True, 0x01, [val])
    if st != 0:
        raise RuntimeError(f"ghi 0x{reg:04X}={val:02X} loi {st}")


def colors(base, rbg_bytes):
    """Ghi tung LED 3 byte [R,B,G] bang block write nhu OpenRGB (fallback tung byte)."""
    for i in range(0, len(rbg_bytes), 3):
        chunk = list(rbg_bytes[i:i + 3])
        ptr(base + i)
        st, _ = P.xfer(g, True, 0x03, [len(chunk)] + chunk)
        if st != 0:
            for k, b in enumerate(chunk):
                wr(base + i + k, b)


def rbg(r, gg, b):
    return bytes([r, b, gg]) * N


def show(tag):
    s = {k: P.ene_read(g, r) for k, r in (("direct", 0x8020), ("mode", 0x8021))}
    e0 = bytes(P.ene_read(g, 0x8160 + i) for i in range(3)).hex()
    d0 = bytes(P.ene_read(g, 0x8100 + i) for i in range(3)).hex()
    print(f"{time.strftime('%H:%M:%S')} {tag}: {s} effect[0]={e0} direct[0]={d0}", flush=True)


saved = P.st6, bytes(P.eff), bytes(P.dirc)
try:
    print("\n>>> A: Effect Static DO (6 s)")
    colors(0x8160, rbg(255, 0, 0))
    wr(0x8021, 0x01); wr(0x8022, 0x00); wr(0x8023, 0x00); wr(0x8020, 0x00); wr(APPLY, 0x01)
    show("A"); time.sleep(6)

    print("\n>>> B: Direct XANH DUONG + apply (6 s)")
    colors(0x8100, rbg(0, 0, 255))
    wr(0x8020, 0x01); wr(APPLY, 0x01)
    show("B"); time.sleep(6)

    print("\n>>> C: Direct XANH LA, khong apply (6 s)")
    colors(0x8100, rbg(0, 255, 0))
    show("C"); time.sleep(6)
finally:
    print("\n>>> D: khoi phuc")
    st, eff, dirc = saved
    colors(0x8160, eff)
    colors(0x8100, dirc)
    wr(0x8021, st["mode"]); wr(0x8022, st["speed"]); wr(0x8023, st["direction"])
    wr(0x8020, st["direct"]); wr(APPLY, 0x01)
    show("D")
