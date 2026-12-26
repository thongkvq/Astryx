#!/usr/bin/env python3
"""Ghi hanh vi ban Python cho parity: Aqua Computer, goi tin TURZX, quota.

Goi thang ham Python goc (aqua_d5next, aqua_leakshield, aqua_ctl, turzx.device,
turzx.quota). Thieu Crypto thi dung shim openssl giong tests/test_turzx_device.py;
thieu usb/hid thi dung thiet bi gia trong tests. Moi du lieu/dduong dan deu la gia.
Cung seed -> cung file tung byte (TZ co dinh, gio/mtime/random tu seed).
"""
from __future__ import annotations

import argparse
import copy
import io
import json
import math
import ntpath
import os
import posixpath
import random
import shutil
import struct
import sys
import tempfile
import time
import types
from datetime import datetime

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
TESTS = os.path.join(ROOT, "tests")
if TESTS not in sys.path:
    sys.path.insert(0, TESTS)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import test_turzx_device as TD  # noqa: E402  (cai DES shim neu thieu Crypto + fake USB)
from PIL import Image  # noqa: E402

from turzx import device as tdev  # noqa: E402
from turzx import quota as tquota  # noqa: E402
import aqua_d5next as d5mod  # noqa: E402
import aqua_leakshield as leakmod  # noqa: E402
import aqua_ctl as ctl  # noqa: E402

LINES: list[dict] = []
COUNTS: dict[str, int] = {}
rng = random.Random(1)

STAMP = 1_766_000_000.0


def enc(v):
    if isinstance(v, bool):
        return v
    if isinstance(v, (bytes, bytearray, memoryview)):
        return {"$b": bytes(v).hex()}
    if isinstance(v, float):
        if math.isnan(v):
            return {"$f": "nan"}
        if math.isinf(v):
            return {"$f": "inf" if v > 0 else "-inf"}
        if v == 0.0 and math.copysign(1.0, v) < 0:
            return {"$f": "-0.0"}
        return v
    if isinstance(v, datetime):
        return {"$dt": v.isoformat()}
    if isinstance(v, (list, tuple)):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        return {str(k): enc(x) for k, x in v.items()}
    if v is None or isinstance(v, (int, str)):
        return v
    raise TypeError(f"enc: {type(v)!r}")


def add_out(fn, args, call):
    a = enc(args)
    try:
        out = call()
        LINES.append({"fn": fn, "args": a, "out": enc(out)})
    except Exception as exc:  # noqa: BLE001 - ghi dung ten lop loi
        LINES.append({"fn": fn, "args": a, "err": type(exc).__name__})
    COUNTS[fn] = COUNTS.get(fn, 0) + 1


def add_mut(fn, args, call):
    a = enc(args)
    work = copy.deepcopy(args)
    try:
        out = call(work)
        LINES.append({"fn": fn, "args": a, "out": enc(out), "args_after": enc(work)})
    except Exception as exc:  # noqa: BLE001
        LINES.append({"fn": fn, "args": a, "err": type(exc).__name__})
    COUNTS[fn] = COUNTS.get(fn, 0) + 1


def rbytes(n):
    return rng.randbytes(n)


def num_list():
    return [
        True, False, None, 0, 1, -5, 10**15, 2**53 + 1, 0.0, -0.0, 1.5, -2.5,
        1e308, 1e-308, float("nan"), float("inf"), float("-inf"),
        "", " ", "1", " 1.5 ", "\t2\n", "1_000", "1__0", "_1", "1_", "nan",
        "NaN", "-inf", "+Infinity", "infinity", "1e3", "1e309", "0x10", "1,5",
        "1%", "+5", "-0", ".5", "5.", "1e", "abc", "  ", "\u00a01\u00a0", "\u0662",
        [1], [], {"a": 1}, {}, (), (1,),
    ]


# ===========================================================================
# aqua_d5next / aqua_leakshield
# ===========================================================================
def _snap_call(mod, connected, ts):
    old = mod.time.time
    mod.time.time = lambda: ts
    try:
        return mod.empty_snapshot(connected)
    finally:
        mod.time.time = old


def record_d5_leak():
    ts_vals = [0.0, 0.5, -0.5, -86400.0, STAMP, STAMP + 0.123456, -1.0, 1e9,
               123456789.987654, 253402300799.0, -0.0, 1.0 / 3.0]
    for fn, mod in (("d5next", d5mod), ("leakshield", leakmod)):
        add_out(f"{fn}.empty_values", [], mod.empty_values)
        for connected in (False, True):
            for ts in ts_vals:
                add_out(f"{fn}.empty_snapshot", [connected, ts],
                        lambda m=mod, c=connected, t=ts: _snap_call(m, c, t))
        for _ in range(30):
            c = rng.choice([True, False])
            t = rng.uniform(-1e9, 2e9)
            add_out(f"{fn}.empty_snapshot", [c, t],
                    lambda m=mod, cc=c, tt=t: _snap_call(m, cc, tt))

    # ---- D5 NEXT valid_report / decode_report
    def d5buf(valid=True, fill=None, length=162):
        b = bytearray(rbytes(length))
        if length:
            b[0] = 1 if valid else rng.choice([0, 2, 3, 0x7F, 0xFF])
        if fill:
            fill(b)
        return bytes(b)

    vb = [b"", b"\x01", b"\x00", b"\x01" * 161, b"\x01" * 162, b"\x01" * 163,
          bytes([1]) + rbytes(161), bytes([1]) + rbytes(162), bytes([2]) + rbytes(161),
          bytes([0]) + rbytes(161), bytes([1]) + rbytes(160), bytes([1]) + rbytes(170),
          bytearray(bytes([1]) + rbytes(161)), bytearray(), b"a" * 162,
          bytes([1]) + b"\x00" * 161, bytes([1]) + b"\xff" * 161]
    for b in vb:
        add_out("d5next.valid_report", [b], lambda bb=b: d5mod.valid_report(bb))
        add_out("d5next.decode_report", [b], lambda bb=b: d5mod.decode_report(bb))
    weird = [
        None, "", "abc", "a" * 200, 0, 1, 5, 161, 162, 200, 300, True, False,
        1.5, 200.5, [], [1], [1] * 161, [1] * 162, [1] + [0] * 161,
        [1] + [256] + [0] * 160, [1] + ["a"] * 161, [1] + [True] * 161,
        {1: 2}, {"k": "v"}, {"a" * i: 1 for i in range(3)},
    ]
    for v in weird:
        add_out("d5next.valid_report", [v], lambda vv=v: d5mod.valid_report(vv))
        add_out("d5next.decode_report", [v], lambda vv=v: d5mod.decode_report(vv))

    def set16(off, val):
        def f(b):
            if off + 2 <= len(b):
                struct.pack_into(">H", b, off, val)
        return f

    for off in (d5mod.FIRMWARE_OFF, d5mod.V12_OFF, d5mod.V5_OFF, d5mod.COOLANT_OFF,
                d5mod.FLOW_OFF, d5mod.PUMP_BASE, d5mod.PUMP_BASE + 2,
                d5mod.PUMP_BASE + 6, d5mod.PUMP_BASE + 8, d5mod.FAN_BASE,
                d5mod.FAN_BASE + 8):
        for val in (0x7FFF, 0xFFFF, 0x0000, 0x8000):
            b = d5buf(True, set16(off, val))
            add_out("d5next.decode_report", [b], lambda bb=b: d5mod.decode_report(bb))
    for off in (d5mod.POWER_CYCLES_OFF,):
        for raw in (b"\x00\x00\x00\x00", b"\x7f\xff\xff\xff", b"\xff\xff\xff\xff"):
            def f(b, o=off, r=raw):
                if o + 4 <= len(b):
                    b[o:o + 4] = r
            b = d5buf(True, f)
            add_out("d5next.decode_report", [b], lambda bb=b: d5mod.decode_report(bb))
    for _ in range(30):
        n = rng.choice([0, 1, 2, 5, 20, 161, 162, 163, 200, 400])
        b = bytearray(rbytes(n))
        if n:
            b[0] = rng.choice([0, 1, 1, 1, 2])
        add_out("d5next.decode_report", [bytes(b)], lambda bb=bytes(b): d5mod.decode_report(bb))

    # ---- LEAKSHIELD decode_report
    def leakbuf(length=512, fill=None):
        b = bytearray(rbytes(length))
        if fill:
            fill(b)
        return bytes(b)

    lb = [b"", b"\x01", b"\x00" * 314, b"\x00" * 315, bytes([1]) + b"\x00" * 314,
          b"\x00" * 510, b"\x00" * 511, b"\x00" * 512, b"\x00" * 513,
          bytearray(b"\x00" * 512), bytearray(b"\x00" * 511), b"a" * 512,
          b"\x00" * 100, b"\x00" * 500]
    for b in lb:
        add_out("leakshield.decode_report", [b], lambda bb=b: leakmod.decode_report(bb))
    leak_weird = [
        None, "", "abc", "a" * 600, 0, 1, 5, 314, 315, 511, 512, 600, True, False,
        1.5, 600.5, [], [1], [1] * 314, [1] * 315, [1] * 511, [1] * 512,
        [1] * 315 + [256], [1] * 300 + ["a"], {"k": "v"},
    ]
    for v in leak_weird:
        add_out("leakshield.decode_report", [v], lambda vv=v: leakmod.decode_report(vv))
    for off in (leakmod.TEMP1_OFF, leakmod.PRESSURE_OFF, leakmod.TEMP2_OFF,
                leakmod.P_MIN_OFF, leakmod.P_TARGET_OFF, leakmod.P_MAX_OFF,
                leakmod.PUMP_OFF, leakmod.FLOW_OFF, leakmod.RESERVOIR_OFF,
                leakmod.FILLED_OFF):
        for val in (0x7FFF, 0xFFFF, 0x0000, 0x8000, 0x7FFE):
            def f(b, o=off, v=val):
                if o + 2 <= len(b):
                    struct.pack_into(">H", b, o, v)
            b = leakbuf(512, f)
            add_out("leakshield.decode_report", [b], lambda bb=b: leakmod.decode_report(bb))
    for _ in range(25):
        n = rng.choice([0, 1, 10, 314, 315, 500, 511, 512, 513, 700])
        b = bytearray(rbytes(n))
        add_out("leakshield.decode_report", [bytes(b)], lambda bb=bytes(b): leakmod.decode_report(bb))


# ===========================================================================
# aqua_ctl
# ===========================================================================
def valid_cfg(device, body=None, corrupt=None):
    n = ctl.CFG_LEN[device]
    b = bytearray(body if body is not None else rbytes(n))
    if len(b) != n:
        raise AssertionError("cfg length")
    b[0] = 3
    if corrupt == "id":
        b[0] = 4
    elif corrupt == "crc":
        b[-1] ^= 0xFF
    else:
        ctl.set_report_crc(b)
    return bytes(b)


def make_old_channel(channel, limits):
    b = bytearray(rbytes(ctl.CFG_LEN["d5"]))
    b[0] = 3
    lim = ctl.CH_LIMITS[channel]
    for key, raw in zip(("min", "max", "fallback"), limits):
        struct.pack_into(">H", b, lim[key], raw)
    ctl.set_report_crc(b)
    return bytes(b)


class FakeAquaDev:
    def __init__(self, hid):
        self.hid = hid

    def open_path(self, path):
        self.path = path

    def close(self):
        pass

    def get_feature_report(self, rid, length):
        cur = self.hid.current
        return bytes(cur[:length])

    def write(self, data):
        d = bytes(data)
        self.hid.writes.append(d)
        if len(d) == self.hid.cfg_len:
            self.hid.current = d
        return len(d)

    def send_feature_report(self, data):
        d = bytes(data)
        self.hid.feature.append(d)
        if len(d) == self.hid.cfg_len:
            self.hid.current = d
        return len(d)


class FakeAquaHid:
    def __init__(self, device, report):
        self.dev = device
        self.cfg_len = ctl.CFG_LEN[device]
        self.pid = ctl.DEV_PID[device]
        self.current = bytes(report)
        self.feature = []
        self.writes = []

    def enumerate(self, vid, pid):
        return [{"path": "fake://aqua", "interface_number": 1, "usage_page": 0xFF00}]

    def device(self):
        return FakeAquaDev(self)


def aqua_manager_case(device, old, action, backup=None):
    tmp = tempfile.mkdtemp(prefix="astryx-parity-")
    try:
        fake = FakeAquaHid(device, old)
        mgr = ctl.AquaManager(hid=fake, sleep=lambda *_: None, clock=lambda: 0.0,
                              config_dir=tmp)
        if backup is not None:
            path = os.path.join(tmp, "aqua_backup", ctl.BACKUP_NAME[device])
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as fh:
                fh.write(backup)
        res = action(mgr)
        sent = [d for d in fake.feature if len(d) == ctl.CFG_LEN[device]]
        rep = sent[0] if sent else None
        if res.get("ok"):
            return {"ok": True, "error": None, "report": rep}
        return {"ok": False, "error": res.get("error"), "report": None}
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def rgb_valid(eid, n=None, device="d5"):
    spec = ctl._EFFECTS[eid]
    cmin, cmax = spec["cmin"], spec["cmax"]
    if n is None:
        n = rng.randint(cmin, cmax) if cmin != cmax else cmin
    rgb = {"effect": eid, "colors": ["#%06x" % rng.randrange(0x1000000) for _ in range(n)]}
    p = {}
    if spec["special"] == "colorswitch":
        need = max(1, n - 1)
        vals = sorted(rng.sample(range(10, 61), need))
        for i in range(need):
            p[f"limit{i + 1}"] = vals[i]
    else:
        for prm in spec["params"]:
            p[prm["key"]] = (rng.randint(prm["min"], prm["max"])
                             if rng.random() < 0.7 else prm["default"])
    rgb["params"] = p
    rgb["flags"] = {f["key"]: rng.choice([True, False]) for f in spec["flags"]}
    return rgb


def record_aqua_ctl():
    # ---- crc
    crc_bufs = [b"", b"\x00", b"\x01", b"\xff", b"123456789", b"\x02\x00\x00\x00\x02\x00\x00\x00\x00\x34\xc6"]
    for n in (1, 2, 3, 4, 5, 7, 8, 9, 10, 16, 32, 64, 100, 161, 255, 256, 512, 750, 809):
        crc_bufs.append(rbytes(n))
    for _ in range(18):
        crc_bufs.append(rbytes(rng.randint(0, 120)))
    for b in crc_bufs:
        add_out("ctl.crc16_usb", [b], lambda bb=b: ctl.crc16_usb(bb))

    # report_crc_ok
    rc_bufs = [b"", b"\x00", b"\x01\x02", b"\x00\x00\x00"]
    for n in (3, 4, 5, 10, 67, 162, 512, 750, 809):
        b = bytearray(rbytes(n))
        ctl.set_report_crc(b)
        rc_bufs.append(bytes(b))
        rc_bufs.append(bytes(b[:-1]) + bytes([b[-1] ^ 1]))
        rc_bufs.append(bytes([b[0] ^ 0x55]) + bytes(b[1:]))
        ctl.set_report_crc(b)
        rc_bufs.append(bytes(b))
    for _ in range(15):
        rc_bufs.append(rbytes(rng.randint(0, 80)))
    for b in rc_bufs:
        add_out("ctl.report_crc_ok", [b], lambda bb=b: ctl.report_crc_ok(bb))

    # set_report_crc
    src_bufs = [b"", b"\x01", b"\x02\x03", b"\x01\x02\x03", bytes([3]) + rbytes(10),
                bytes([3]) + rbytes(809), bytes([3]) + rbytes(750)]
    for n in (4, 5, 6, 11, 67, 100, 162, 512, 900):
        src_bufs.append(rbytes(n))
    for _ in range(30):
        src_bufs.append(rbytes(rng.randint(0, 90)))
    for b in src_bufs:
        add_out_mut_case = bytearray(b)
        old = ctl.set_report_crc
        add_mut("ctl.set_report_crc", [bytearray(b)],
                lambda w: ctl.set_report_crc(w[0]))
        del add_out_mut_case, old

    # _to_float
    for v in num_list():
        add_out("ctl._to_float", [v], lambda vv=v: ctl._to_float(vv))
    for s in ["1_2_3", "  +1_0.5_0e1_0  ", "1e-3", "-0", "0", "00", "1.", ".1",
              " 1 , 5 ", "1\u00a0000", "12abc", "\u2212 5", "1 000"]:
        add_out("ctl._to_float", [s], lambda ss=s: ctl._to_float(ss))

    # _num
    labels = ["Độ sáng", "Phần trăm", "Nhiệt độ", "x", "", "Ngưỡng 1", "Bơm"]
    for i, v in enumerate(num_list()):
        lab = labels[i % len(labels)]
        add_out("ctl._num", [v, lab], lambda vv=v, ll=lab: ctl._num(vv, ll))

    # _raw_u16
    rb = []
    for n in (0, 1, 2, 3, 4, 5, 10, 20):
        for off in (-2, -1, 0, 1, n - 2, n - 1, n, n + 1, 100):
            rb.append((rbytes(n), off))
    for _ in range(25):
        n = rng.randint(0, 20)
        rb.append((rbytes(n), rng.randint(-3, n + 3)))
    for b, off in rb:
        add_out("ctl._raw_u16", [b, off], lambda bb=b, o=off: ctl._raw_u16(bb, o))

    # _put_u16
    pb = []
    for n in (0, 1, 2, 3, 4, 10, 20):
        for off in (-12, -n - 1, -n, -2, -1, 0, 1, n - 2, n - 1, n):
            pb.append((bytearray(rbytes(n)), off, rng.choice([0, 1, 255, 256, 65535, 65536, -1, -32768, 70000])))
    for _ in range(25):
        n = rng.randint(0, 20)
        pb.append((bytearray(rbytes(n)), rng.randint(-n - 2, n + 2),
                   rng.randint(-100000, 100000)))
    for b, off, val in pb:
        add_mut("ctl._put_u16", [bytearray(b), off, val],
                lambda w, o=off, v=val: ctl._put_u16(w[0], o, v))

    # _scaled
    scal = []
    for n in (0, 1, 2, 3, 5, 10):
        for off in (-1, 0, 1, n - 2, n):
            scal.append((rbytes(n), off, rng.choice([100.0, 10.0, 1.0, 0.5, 3.0])))
    for _ in range(25):
        n = rng.randint(0, 12)
        scal.append((rbytes(n), rng.randint(-2, n + 2),
                     rng.choice([100.0, 10.0, 1.0, 0.5, 3.0, -100.0, 1e-9])))
    for off in (0, 1):
        for div in (0.0, -0.0, float("nan"), float("inf"), float("-inf"), 1e300, -1.0):
            scal.append((bytes([0x12, 0x34, 0x7F, 0xFF]), off, div))
    for raw, off, div in scal:
        b = bytearray(raw)
        if len(b) >= off + 2 and off >= 0:
            pass
        add_out("ctl._scaled", [bytes(b), off, div],
                lambda bb=bytes(b), o=off, d=div: ctl._scaled(bb, o, d))
    # crafted 0x7FFF with div 0 -> None truoc khi chia
    for raw in (b"\x7f\xff\x00", b"\x00\x00\x00", b"\xff\xff\x00"):
        add_out("ctl._scaled", [raw, 0, 0.0], lambda bb=raw: ctl._scaled(bb, 0, 0.0))

    # effects
    add_out("ctl.effects", [], ctl.effects)

    # _parse_color
    color_vals = [
        "#ffffff", "#000000", "#AbCdEf", " #ff00ff ", "\t#00ff00\n", "#1234567",
        "#fff", "#12345", "ffffff", "", " ", "#12345\n", "#12345g", "#GGGGGG",
        "#ff00ff\n", "\n#ff00ff", "# 12345", "#-12345", "#+12345", "#fffff€",
        "##ffffff", "#fff #fff", "#FFFFFF", "#abcdef", "#ABCDEF", "#a1B2c3",
        None, 123, True, False, 1.5, ["#ffffff"], {"v": "#ffffff"}, b"#ffffff",
        (), 0, " #123456 ", "\u00a0#123456\u00a0",
        "#000000", "#aAbBcC", " #AbCdEf ", "#12345678", "#1234", "#123",
        "#ffffff ", "  #ffffff", "#fFfFfF", "#00000g", "#00000 ", " #00000",
    ]
    for i, v in enumerate(color_vals):
        add_out("ctl._parse_color", [v, i % 6],
                lambda vv=v, ii=i: ctl._parse_color(vv, ii % 6))

    # rgb_to_hsv_units / hsv_units_to_hex
    hsv_in = []
    base_vals = [0, 1, 2, 10, 50, 100, 127, 128, 200, 254, 255, 256, -1, 0.0, 0.5,
                 1.5, 127.5, 254.999, -0.4, 300.25, 1e-9, True, False,
                 float("nan"), float("inf"), float("-inf"), "1", None, [1], {"a": 1}]
    for r in base_vals:
        hsv_in.append((r, rng.choice(base_vals), rng.choice(base_vals)))
    for _ in range(30):
        hsv_in.append((rng.randint(0, 300), rng.randint(0, 300), rng.randint(0, 300)))
    for _ in range(15):
        hsv_in.append((rng.uniform(-10, 300), rng.uniform(-10, 300), rng.uniform(-10, 300)))
    for _ in range(10):
        hsv_in.append((rng.choice([float("nan"), float("inf"), float("-inf")]),
                       rng.choice([0, 1, 100, 255, float("nan"), float("inf")]),
                       rng.choice([0, 1, 100, 255, float("nan"), float("inf")])))
    for r, g, b in hsv_in:
        add_out("ctl.rgb_to_hsv_units", [r, g, b],
                lambda rr=r, gg=g, bb=b: ctl.rgb_to_hsv_units(rr, gg, bb))

    hex_in = []
    hvals = [0, 1, 2, 767, 768, 1535, 1536, 1537, -1, -1536, -1537, 10.5, 1535.9,
             "12", " 12 ", "1_0", "1.5", "", "abc", True, False, None, [1], {},
             float("nan"), float("inf"), float("-inf")]
    svals = [0, 1, 127, 255, 256, -1, 0.5, 100.5, 255.9, "12", "abc", True, False,
             None, [1], {}, float("nan"), float("inf"), float("-inf")]
    for h in hvals[:20]:
        hex_in.append((h, rng.choice(svals), rng.choice(svals)))
    for _ in range(30):
        hex_in.append((rng.randint(-2000, 3000), rng.choice(svals), rng.choice(svals)))
    for _ in range(10):
        hex_in.append((rng.choice(hvals), rng.choice(svals), rng.choice(svals)))
    for h, s, v in hex_in:
        add_out("ctl.hsv_units_to_hex", [h, s, v],
                lambda hh=h, ss=s, vv=v: ctl.hsv_units_to_hex(hh, ss, vv))

    # _validate_rgb
    effects_ids = list(ctl._ORDER)
    for eid in effects_ids:
        for _ in range(2):
            rgb = rgb_valid(eid)
            add_out("ctl._validate_rgb", ["d5", rgb],
                    lambda r=rgb: ctl._validate_rgb("d5", r))
        rgb = rgb_valid(eid)
        add_out("ctl._validate_rgb", ["leak", rgb],
                lambda r=rgb: ctl._validate_rgb("leak", r))
    for eid in effects_ids:
        rgb = rgb_valid(eid)
        if "colors" in rgb:
            rgb["colors"] = rgb["colors"][:-1] if rgb["colors"] else rgb["colors"]
        add_out("ctl._validate_rgb", ["d5", rgb], lambda r=rgb: ctl._validate_rgb("d5", r))

    bad_rgbs = [
        None, {}, [], "x", 0, {"effect": "nope"}, {"effect": None},
        {"effect": 1}, {"effect": ["single"]},
        {"effect": "single", "colors": ["#ffffff", "#000000"]},
        {"effect": "single", "colors": []},
        {"effect": "single", "colors": None},
        {"effect": "single", "colors": "#ffffff"},
        {"effect": "single", "colors": ["bad"]},
        {"effect": "single", "colors": [None]},
        {"effect": "single", "colors": ["#ffffff"], "params": None, "flags": None},
        {"effect": "single", "colors": ["#ffffff"], "params": []},
        {"effect": "single", "colors": ["#ffffff"], "params": {"bogus": 1}},
        {"effect": "single", "colors": ["#ffffff"], "flags": []},
        {"effect": "single", "colors": ["#ffffff"], "flags": {"bogus": True}},
        {"effect": "single", "colors": ["#ffffff"], "flags": {"fade": True}},
        {"effect": "blinking", "colors": ["#ffffff", "#000000"],
         "flags": {"fade_in": 1}},
        {"effect": "blinking", "colors": ["#ffffff", "#000000"],
         "flags": {"fade_in": "true"}},
        {"effect": "blinking", "colors": ["#ffffff", "#000000"],
         "flags": {"fade_in": None}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": 101}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": -1}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": "60"}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": "abc"}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": True}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": float("nan")}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": float("inf")}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": 60.5}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": 2.5}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": 1.5}},
        {"effect": "breathing", "colors": ["#ffffff"], "params": {"speed": None}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {"limit1": 25}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {"limit1": 9}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {"limit1": 61}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000", "#0000ff"],
         "params": {"limit1": 30, "limit2": 30}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000", "#0000ff"],
         "params": {"limit1": 30, "limit2": 20}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {"limit1": 25, "extra": 1}},
        {"effect": "colorswitch", "colors": ["#00ff00", "#ff0000"],
         "params": {"limit1": 25}, "flags": {"blink": True}},
    ]
    for rgb in bad_rgbs:
        add_out("ctl._validate_rgb", ["d5", rgb],
                lambda r=rgb: ctl._validate_rgb("d5", r))
    for dev in ["leak", "x", None, 1, True, ["d5"], {"d": "d5"}, "D5", " d5 "]:
        rgb = rgb_valid("single")
        add_out("ctl._validate_rgb", [dev, rgb],
                lambda d=dev, r=rgb: ctl._validate_rgb(d, r))
    for _ in range(25):
        eid = rng.choice(effects_ids)
        spec = ctl._EFFECTS[eid]
        rgb = {"effect": eid,
               "colors": ["#%06x" % rng.randrange(0x1000000)
                          for _ in range(rng.randint(0, 4))],
               "params": {},
               "flags": {}}
        for prm in spec["params"]:
            if rng.random() < 0.5:
                rgb["params"][prm["key"]] = rng.choice(
                    [prm["min"], prm["max"], prm["default"], prm["min"] - 1,
                     prm["max"] + 1, float("nan"), "x"])
        if spec["params"] and rng.random() < 0.3:
            rgb["params"]["bogus"] = 1
        for fl in spec["flags"]:
            if rng.random() < 0.5:
                rgb["flags"][fl["key"]] = rng.choice([True, False, 0, 1, "x"])
        add_out("ctl._validate_rgb", [rng.choice(["d5", "leak"]), rgb],
                lambda r=rgb: ctl._validate_rgb("d5", r))

    # _encode_rgb_validated
    for eid in effects_ids:
        for _ in range(3):
            rgb = rgb_valid(eid)
            v = ctl._validate_rgb("d5", rgb)
            spec = ctl._EFFECTS[v["effect"]]
            n = rng.choice([67, 67, 80, 90])
            block = bytearray(rbytes(n))
            add_mut("ctl._encode_rgb_validated", [block, spec, v],
                    lambda w: ctl._encode_rgb_validated(w[0], w[1], w[2]))

    # encode_rgb_block
    enc_cases = []
    for eid in effects_ids:
        dev = "d5" if eid == "colorswitch" else rng.choice(["d5", "leak"])
        rgb = rgb_valid(eid)
        enc_cases.append((bytes(rbytes(67)), dev, rgb))
    for n in (0, 1, 66, 68, 80, 100):
        enc_cases.append((bytes(rbytes(n)), "d5", rgb_valid("single")))
    for dev in ["x", None, 1, True, "", "D5"]:
        enc_cases.append((bytes(rbytes(67)), dev, rgb_valid("single")))
    for _ in range(20):
        enc_cases.append((bytes(rbytes(rng.choice([67, 67, 67, 70]))),
                          rng.choice(["d5", "leak", "x"]),
                          rgb_valid(rng.choice(effects_ids))))
    for block, dev, rgb in enc_cases:
        add_out("ctl.encode_rgb_block", [block, dev, rgb],
                lambda b=block, d=dev, r=rgb: ctl.encode_rgb_block(b, d, r))

    # decode_rgb_block
    dec_cases = []
    for b in [b"", b"\x01", rbytes(10), rbytes(66), rbytes(67), rbytes(68), rbytes(80),
              b"\x01" + rbytes(66), b"\x03" + rbytes(66), b"\x12" + rbytes(66),
              b"\x05" + rbytes(66), b"\x00" * 67, b"\xff" * 67]:
        dec_cases.append((b, rng.choice([None, "d5", "leak", "x"])))
    for code in list(range(0, 22)) + [0xFF]:
        b = bytearray(rbytes(67))
        b[0] = code
        dec_cases.append((bytes(b), rng.choice([None, "d5", "leak"])))
    for eid in effects_ids:
        dev = "d5"
        rgb = rgb_valid(eid)
        blk = bytes(ctl.encode_rgb_block(bytes(rbytes(67)), dev, rgb))
        dec_cases.append((blk, dev))
        dec_cases.append((blk, None))
        dec_cases.append((blk, "leak" if dev == "d5" else "d5"))
    weird_blocks = [None, "", "a" * 67, "a" * 10, [], [], [1] * 67, [1] * 10,
                    [1] * 67 + [256], [1], 0, 123, 1.5, True, False, {},
                    {str(i): i for i in range(67)}, bytearray(rbytes(67))]
    for b in weird_blocks:
        dec_cases.append((b, None))
    for _ in range(15):
        dec_cases.append((rbytes(rng.choice([0, 10, 66, 67, 68, 100])),
                          rng.choice([None, "d5", "leak", "x", 1, True])))
    for b, dev in dec_cases:
        add_out("ctl.decode_rgb_block", [b, dev],
                lambda bb=b, d=dev: ctl.decode_rgb_block(bb, d))

    # _update_rgb_block
    uc = []
    for _ in range(20):
        eid = rng.choice([e for e in effects_ids if e != "colorswitch"])
        dev = rng.choice(["d5", "leak"])
        zone = rng.choice(["ring", "header"])
        rgb = rgb_valid(eid) if eid != "colorswitch" else None
        if rgb is None:
            continue
        n = rng.choice([809 if dev == "d5" else 750, 900, 750, 809])
        uc.append((bytearray(rbytes(n)), dev, zone, rgb))
    for n in (0, 1, 66, 67, 100, 242, 243, 300, 309, 310, 311, 500, 576, 577, 643, 644, 645):
        for dev, zone in (("d5", "header"), ("d5", "ring"), ("leak", "ring")):
            uc.append((bytearray(rbytes(n)), dev, zone, rgb_valid("single")))
    for dev, zone in [("d5", "x"), ("x", "ring"), (None, "ring"), (1, "ring"),
                      ("leak", "header"), ("d5", None), ("d5", 1), ("leak", "ring")]:
        rgb = rgb_valid("single")
        uc.append((bytearray(rbytes(809 if dev == "d5" else 750)), dev, zone, rgb))
    for _ in range(15):
        eid = rng.choice(effects_ids)
        if eid == "colorswitch":
            dev, rgb = "d5", rgb_valid(eid)
        else:
            dev, rgb = rng.choice(["d5", "leak"]), rgb_valid(eid)
        n = 809 if dev == "d5" else 750
        uc.append((bytearray(rbytes(n)), dev, rng.choice(["ring", "header"]),
                   rgb))
    for buf, dev, zone, rgb in uc:
        add_mut("ctl._update_rgb_block", [buf, dev, zone, rgb],
                lambda w, d=dev, z=zone, r=rgb: ctl._update_rgb_block(w[0], d, z, r))

    # _restore_writable
    rw = []
    lens = [0, 1, 5, 10, 50, 100, 200, 236, 237, 238, 239, 240, 243, 300, 310,
            311, 573, 574, 576, 577, 644, 663, 729, 730, 750, 809, 900]
    for i, n in enumerate(lens):
        dev = "d5" if i % 2 == 0 else "leak"
        m = lens[(i * 7 + 3) % len(lens)]
        rw.append((rbytes(n), rbytes(m), dev))
    for _ in range(20):
        dev = rng.choice(["d5", "leak"])
        n = rng.choice([809, 900, 750, 730, 300, 100, 0])
        m = rng.choice([809, 750, 900, 730, 310, 0, 67])
        rw.append((rbytes(n), rbytes(m), dev))
    for _ in range(8):
        dev = rng.choice(["d5", "leak"])
        n = 809 if dev == "d5" else 750
        old = rbytes(n)
        backup = bytearray(old)
        for _ in range(10):
            backup[rng.randrange(n)] ^= 0xFF
        rw.append((old, bytes(backup), dev))
    for dev in ["x", None, 1, True, "", "D5", "LEAK"]:
        rw.append((rbytes(809), rbytes(809), dev))
    for old, backup, dev in rw:
        add_out("ctl._restore_writable", [old, backup, dev],
                lambda o=old, b=backup, d=dev: ctl._restore_writable(o, b, d))

    # _decode_limits
    dl = []
    for n in (0, 1, 2, 47, 48, 49, 50, 51, 52, 53, 57, 58, 59, 60, 61, 62, 63, 64,
              65, 100, 150, 230, 750, 809):
        rep = rbytes(n)
        dl.append((rep, rng.choice(["pump", "fan"])))
    for _ in range(25):
        dl.append((rbytes(rng.randint(0, 250)), rng.choice(["pump", "fan"])))
    for ch in ["x", None, 1, True, "", "Pump", "FAN", 1.5]:
        dl.append((rbytes(rng.randint(0, 100)), ch))
    for rep, ch in dl:
        add_out("ctl._decode_limits", [rep, ch],
                lambda r=rep, c=ch: ctl._decode_limits(r, c))

    # decode_channel
    dc = []
    for n in (0, 1, 2, 56, 57, 62, 64, 65, 66, 67, 100, 149, 150, 151, 152, 153,
              154, 170, 171, 202, 203, 233, 234, 235, 300, 500, 750, 809, 900):
        for ch in ("pump", "fan"):
            dc.append((rbytes(n), ch))
    for _ in range(25):
        dc.append((rbytes(rng.randint(0, 900)), rng.choice(["pump", "fan"])))
    for ch in ["x", None, 1, True, "", "Pump", "FAN", 1.5]:
        dc.append((rbytes(rng.randint(0, 300)), ch))
    for rep, ch in dc:
        add_out("ctl.decode_channel", [rep, ch],
                lambda r=rep, c=ch: ctl.decode_channel(r, c))

    # decode_light
    dl2 = []
    for n in (0, 1, 236, 237, 238, 239, 240, 241, 570, 571, 572, 573, 574, 575,
              749, 750, 809, 900):
        for dev in ("d5", "leak"):
            dl2.append((rbytes(n), dev))
    for _ in range(25):
        dl2.append((rbytes(rng.randint(0, 809)), rng.choice(["d5", "leak"])))
    for dev in ["x", None, 1, True, "", "D5", 1.5]:
        dl2.append((rbytes(rng.randint(0, 809)), dev))
    for rep, dev in dl2:
        add_out("ctl.decode_light", [rep, dev],
                lambda r=rep, d=dev: ctl.decode_light(r, d))

    # decode_d5_config / decode_leak_config / decode_config
    for n in (0, 1, 2, 10, 67, 100, 150, 162, 200, 242, 243, 244, 310, 311, 512,
              662, 663, 664, 729, 730, 731, 750, 809, 900):
        rep = rbytes(n)
        add_out("ctl.decode_d5_config", [rep], lambda r=rep: ctl.decode_d5_config(r))
    for _ in range(20):
        rep = rbytes(rng.randint(0, 900))
        add_out("ctl.decode_d5_config", [rep], lambda r=rep: ctl.decode_d5_config(r))
    for n in (0, 1, 2, 100, 300, 310, 500, 570, 573, 577, 578, 644, 645, 662,
              663, 664, 750, 900, 3, 5, 20, 572, 575, 576, 579, 580):
        rep = rbytes(n)
        add_out("ctl.decode_leak_config", [rep], lambda r=rep: ctl.decode_leak_config(r))
    for _ in range(20):
        rep = rbytes(rng.randint(0, 900))
        add_out("ctl.decode_leak_config", [rep], lambda r=rep: ctl.decode_leak_config(r))
    for dev in ("d5", "leak", "x", None, 1, True, "", "D5", 1.5):
        for _ in range(5):
            rep = rbytes(rng.choice([0, 10, 67, 100, 243, 300, 663, 730, 750, 809]))
            add_out("ctl.decode_config", [dev, rep],
                    lambda d=dev, r=rep: ctl.decode_config(d, r))

    # _parse_curve
    def curve_valid(channel, counts=16):
        pts = []
        t = rng.uniform(10.0, 20.0)
        p = 20.0 if channel == "pump" else 0.0
        for i in range(counts):
            if i:
                t = min(60.0, t + rng.choice([0.1, 0.2, 0.5, 1.0, 2.5]))
                p = min(100.0, p + rng.choice([0.0, 0.0, 1.0, 5.0]))
            if rng.random() < 0.15:
                pts.append([int(round(t)), int(round(p))])
            else:
                pts.append([round(t, 3), round(p, 3)])
        if channel == "pump":
            if pts[-1][1] < 60.0:
                pts[-1][1] = rng.choice([60.0, 75.5, 100.0])
            pts = [[t, max(20.0, p)] for t, p in pts]
            for i in range(1, len(pts)):
                if pts[i][0] < pts[i - 1][0] + 0.1:
                    pts[i][0] = min(60.0, pts[i - 1][0] + 0.1)
        # dam bao khong giam p / khong giam t
        for i in range(1, len(pts)):
            if pts[i][1] < pts[i - 1][1]:
                pts[i][1] = pts[i - 1][1]
            if pts[i][0] - pts[i - 1][0] < 0.1 - 1e-9:
                pts[i][0] = min(60.0, pts[i - 1][0] + 0.2)
        if pts[-1][1] < (60.0 if channel == "pump" else 0.0):
            pts[-1][1] = 60.0 if channel == "pump" else pts[-1][1]
        return pts

    pc = []
    for ch in ("pump", "fan", "x", None, 1, True, "PUMP", ""):
        pc.append((ch, curve_valid("pump" if ch == "pump" else "fan")))
    for _ in range(20):
        pc.append((rng.choice(["pump", "fan"]), curve_valid(rng.choice(["pump", "fan"]))))
    base = curve_valid("fan")
    bad_curves = [
        None, {}, [], "x", 16, [1] * 16, base[:-1], base + [[60.0, 60.0]],
        [[10.0, 0.0]] * 15 + [[10.0, 0.0], [11.0, 0.0]],
        [None] + base[1:], [[10.0]] + base[1:], [[10.0, 0.0, 1.0]] + base[1:],
        [[9.99, 0.0]] + base[1:], [[60.01, 0.0]] + base[1:],
        [[10.0, 0.0], [10.05, 0.0]] + base[2:],
        [[10.0, 5.0], [12.0, 4.0]] + base[2:],
        [[10.0, -1.0]] + base[1:], [[10.0, 100.01]] + base[1:],
        [[float("nan"), 0.0]] + base[1:], [[10.0, float("nan")]] + base[1:],
        [[float("inf"), 0.0]] + base[1:], [[10.0, float("inf")]] + base[1:],
        [["10", "0"]] + base[1:], [[True, False]] + base[1:],
        [[10.0, None]] + base[1:], [[None, 0.0]] + base[1:],
        [[10.0, 0.0]] * 15 + [[60.0, 60.0], [60.0, 60.0]],
        [[10.0, 0.0]] * 15 + [[10.0 + 15 * 0.1, 0.0]],
    ]
    for ch in ("pump", "fan", "x"):
        for c in bad_curves:
            pc.append((ch, c))
    for ch, c in pc:
        add_out("ctl._parse_curve", [ch, c], lambda cch=ch, cc=c: ctl._parse_curve(cch, cc))

    # validate_channel_patch
    vp = []
    for ch in ("pump", "fan", "x", None, 1, True, "", "PUMP"):
        for pct in [0, 0.0, 19.99, 20, 20.0, 50, 60.5, 85, 100, 100.0, 100.1, -0.1,
                    -5, 150, "50", " 60 ", "60.5", "nan", "inf", True, False, None,
                    float("nan"), float("inf"), float("-inf")]:
            vp.append((ch, {"mode": "manual", "pct": pct}))
    for ch in ("pump", "fan"):
        for _ in range(8):
            vp.append((ch, {"mode": "curve", "curve": curve_valid(ch)}))
        for c in bad_curves[:12]:
            vp.append((ch, {"mode": "curve", "curve": c}))
    for patch in [None, {}, [], "x", 1, True, {"mode": "pid"}, {"mode": None},
                  {"mode": "manual"}, {"mode": "curve"}, {"mode": "manual", "pct": 50, "extra": 1},
                  {"mode": "curve", "curve": base, "extra": 1}, {"pct": 50}]:
        vp.append(("fan", patch))
        vp.append(("pump", patch))
    for ch, patch in vp:
        add_out("ctl.validate_channel_patch", [ch, patch],
                lambda c=ch, p=patch: ctl.validate_channel_patch(c, p))

    # _validate_light_patch
    lp = []
    for val in [0, 0.0, 0.5, 1.5, 2.5, 49.5, 50, 99.5, 100, 100.0, 100.1, -0.1,
                -1, 150, "0", "50", " 60 ", "1_0", "100.5", "nan", "inf", "abc",
                True, False, None, float("nan"), float("inf"), float("-inf"),
                [50], {"v": 50}]:
        lp.append({"brightness": val})
    for val in [True, False, 1, 0, "true", "", None, [True], {"v": True}, 1.0, 0.0]:
        lp.append({"on": val})
    for patch in [None, {}, [], "x", 1, True, {"brightness": 50, "on": True},
                  {"on": False, "brightness": 20}, {"x": 1}, {"brightness": 10, "x": 1},
                  {"on": True, "x": 1}, {"brightness": None, "on": True}]:
        lp.append(patch)
    for patch in lp:
        add_out("ctl._validate_light_patch", [patch],
                lambda p=patch: ctl._validate_light_patch(p))

    # set_channel
    sc = []
    limits_variants = [
        (2000, 8500, 10000),      # 20 - 85
        (1000, 8500, 10000),      # 10 -> low 20
        (0x7FFF, 0x7FFF, 0x7FFF), # none -> 20..100
        (3000, 12000, 15000),     # 30..120
        (0, 0, 0),                # 0..0
        (10000, 5000, 10000),     # min > max
        (2000, 10000, 0x7FFF),
    ]
    for i, lim in enumerate(limits_variants):
        if i >= 5:
            break
        ch = "pump" if i % 2 == 0 else "fan"
        old = make_old_channel("pump", lim) if ch == "pump" else make_old_channel("fan", lim)
        for pct in [19.5, 20, 50, 84.99, 85, 85.01, 100, 120]:
            patch = {"mode": "manual", "pct": pct}
            add_out("ctl.set_channel", [old, ch, patch],
                    lambda o=old, c=ch, p=patch: aqua_manager_case(
                        "d5", o, lambda m: m.set_channel(c, p)))
    old = valid_cfg("d5")
    for ch in ["pump", "fan"]:
        for c in [curve_valid(ch), bad_curves[0], bad_curves[6], bad_curves[13]]:
            patch = {"mode": "curve", "curve": c}
            add_out("ctl.set_channel", [old, ch, patch],
                    lambda o=old, cc=ch, p=patch: aqua_manager_case(
                        "d5", o, lambda m: m.set_channel(cc, p)))
    for ch in ["x", None, 1, True, "", "Pump"]:
        patch = {"mode": "manual", "pct": 50}
        add_out("ctl.set_channel", [old, ch, patch],
                lambda o=old, cc=ch, p=patch: aqua_manager_case(
                    "d5", o, lambda m: m.set_channel(cc, p)))
    for patch in [None, {}, {"mode": "pid"}, {"mode": "manual"}, {"mode": "curve"}]:
        add_out("ctl.set_channel", [old, "fan", patch],
                lambda o=old, p=patch: aqua_manager_case(
                    "d5", o, lambda m: m.set_channel("fan", p)))
    # unchanged + chained
    for ch in ("pump", "fan"):
        for _ in range(3):
            o = valid_cfg("d5")
            patch = rng.choice([
                {"mode": "manual", "pct": rng.randint(20, 100)},
                {"mode": "curve", "curve": curve_valid(ch)},
            ])
            res = aqua_manager_case("d5", o, lambda m: m.set_channel(ch, patch))
            add_out("ctl.set_channel", [o, ch, patch],
                    lambda oo=o, cc=ch, p=patch: aqua_manager_case(
                        "d5", oo, lambda m: m.set_channel(cc, p)))
            if res["ok"] and res["report"] is not None:
                o2 = res["report"]
                add_out("ctl.set_channel", [o2, ch, patch],
                        lambda oo=o2, cc=ch, p=patch: aqua_manager_case(
                            "d5", oo, lambda m: m.set_channel(cc, p)))

    # set_light
    for dev in ("d5", "leak"):
        for patch in [{"brightness": 0}, {"brightness": 1}, {"brightness": 50},
                      {"brightness": 99}, {"brightness": 100}, {"brightness": 0.5},
                      {"brightness": 1.5}, {"brightness": 2.5}, {"brightness": 50.4},
                      {"brightness": 50.5}, {"brightness": 49.5}, {"brightness": "60"},
                      {"brightness": " 1_0 "}, {"brightness": 150}, {"brightness": -1},
                      {"brightness": "abc"}, {"brightness": True},
                      {"brightness": None}, {"brightness": float("nan")},
                      {"on": True}, {"on": False}, {"on": 1}, {"on": 0},
                      {"brightness": 30, "on": True}, {"brightness": 30, "on": False},
                      {"on": True, "brightness": 70}, {"x": 1}, {}]:
            o = valid_cfg(dev)
            add_out("ctl.set_light", [dev, patch, o],
                    lambda oo=o, d=dev, p=patch: aqua_manager_case(
                        dev, oo, lambda m: m.set_light(d, p)))
        for _ in range(4):
            o = valid_cfg(dev)
            patch = rng.choice([{"brightness": rng.randint(0, 100)},
                                {"on": rng.choice([True, False])},
                                {"brightness": rng.randint(0, 100),
                                 "on": rng.choice([True, False])}])
            res = aqua_manager_case(dev, o, lambda m: m.set_light(dev, patch))
            add_out("ctl.set_light", [dev, patch, o],
                    lambda oo=o, d=dev, p=patch: aqua_manager_case(
                        dev, oo, lambda m: m.set_light(d, p)))
            if res["ok"] and res["report"] is not None:
                add_out("ctl.set_light", [dev, patch, res["report"]],
                        lambda oo=res["report"], d=dev, p=patch: aqua_manager_case(
                            dev, oo, lambda m: m.set_light(d, p)))
    for dev in ["x", None, 1, True, "", "D5"]:
        o = valid_cfg("d5")
        patch = {"on": True}
        add_out("ctl.set_light", [dev, patch, o],
                lambda d=dev, p=patch, oo=o: aqua_manager_case(
                    "d5", oo, lambda m: m.set_light(d, p)))
    for patch in [None, {}, [], "x", 1, True]:
        o = valid_cfg("leak")
        add_out("ctl.set_light", ["leak", patch, o],
                lambda d="leak", p=patch, oo=o: aqua_manager_case(
                    "leak", oo, lambda m: m.set_light(d, p)))

    # set_rgb
    for dev, zone in [("d5", "ring"), ("d5", "header"), ("leak", "ring")]:
        eids = [e for e in effects_ids if e != "colorswitch"] if dev == "leak" else effects_ids
        for _ in range(4):
            eid = rng.choice(eids)
            rgb = rgb_valid(eid)
            o = valid_cfg(dev)
            add_out("ctl.set_rgb", [dev, zone, rgb, o],
                    lambda oo=o, d=dev, z=zone, r=rgb: aqua_manager_case(
                        dev, oo, lambda m: m.set_rgb(d, z, r)))
    for dev, zone, rgb in [
        ("d5", "ring", rgb_valid("colorswitch")),
        ("d5", "header", rgb_valid("rainbow")),
        ("leak", "ring", rgb_valid("single")),
        ("leak", "ring", rgb_valid("colorswitch")),
        ("leak", "header", rgb_valid("single")),
        ("d5", "x", rgb_valid("single")),
        ("x", "ring", rgb_valid("single")),
        (None, "ring", rgb_valid("single")),
        (1, "ring", rgb_valid("single")),
        ("d5", None, rgb_valid("single")),
        ("d5", 1, rgb_valid("single")),
        ("d5", "ring", None),
        ("d5", "ring", {}),
        ("d5", "ring", "x"),
        ("d5", "ring", {"effect": "nope"}),
        ("d5", "ring", {"effect": "single", "colors": []}),
        ("d5", "ring", {"effect": "single", "colors": ["bad"]}),
        ("d5", "ring", {"effect": "breathing", "colors": ["#ffffff"],
                        "params": {"speed": 101}}),
    ]:
        o = valid_cfg("leak" if dev == "leak" else "d5")
        add_out("ctl.set_rgb", [dev, zone, rgb, o],
                lambda oo=o, d=dev, z=zone, r=rgb: aqua_manager_case(
                    "d5" if d != "leak" else "leak", oo,
                    lambda m: m.set_rgb(d, z, r)))
    for dev, zone in [("d5", "header"), ("leak", "ring")]:
        eids = [e for e in effects_ids if e != "colorswitch"] if dev == "leak" else effects_ids
        for _ in range(5):
            eid = rng.choice(eids)
            rgb = rgb_valid(eid)
            o = valid_cfg(dev)
            res = aqua_manager_case(dev, o, lambda m: m.set_rgb(dev, zone, rgb))
            add_out("ctl.set_rgb", [dev, zone, rgb, o],
                    lambda oo=o, d=dev, z=zone, r=rgb: aqua_manager_case(
                        dev, oo, lambda m: m.set_rgb(d, z, r)))
            if res["ok"] and res["report"] is not None:
                add_out("ctl.set_rgb", [dev, zone, rgb, res["report"]],
                        lambda oo=res["report"], d=dev, z=zone, r=rgb: aqua_manager_case(
                            dev, oo, lambda m: m.set_rgb(d, z, r)))

    # restore
    for dev, n in (("d5", 809), ("leak", 750)):
        for _ in range(8):
            old = valid_cfg(dev)
            backup = valid_cfg(dev)
            add_out("ctl.restore", [dev, old, backup],
                    lambda d=dev, o=old, b=backup: aqua_manager_case(
                        dev, o, lambda m: m.restore(d), backup=b))
        for _ in range(4):
            old = valid_cfg(dev)
            backup = bytearray(valid_cfg(dev))
            for _ in range(20):
                backup[rng.randrange(n)] ^= 0xFF
            ctl.set_report_crc(backup)
            backup = bytes(backup)
            add_out("ctl.restore", [dev, old, backup],
                    lambda d=dev, o=old, b=backup: aqua_manager_case(
                        dev, o, lambda m: m.restore(d), backup=b))
        old = valid_cfg(dev)
        add_out("ctl.restore", [dev, old, old],
                lambda d=dev, o=old: aqua_manager_case(
                    dev, o, lambda m: m.restore(d), backup=o))
        add_out("ctl.restore", [dev, old, None],
                lambda d=dev, o=old: aqua_manager_case(
                    dev, o, lambda m: m.restore(d), backup=None))
        for bad in [b"", b"\x03" * (n - 1), b"\x03" * (n + 1), rbytes(n),
                    b"\x04" + rbytes(n - 1), bytes([3]) + rbytes(n - 1)]:
            b = bytearray(bad)
            if len(b) == n and b[0] == 3:
                ctl.set_report_crc(b)
                b[-1] ^= 0x01
            add_out("ctl.restore", [dev, old, bytes(b)],
                    lambda d=dev, o=old, bb=bytes(b): aqua_manager_case(
                        dev, o, lambda m: m.restore(d), backup=bb))
    for dev in ["x", None, 1, True, "", "D5"]:
        old = valid_cfg("d5")
        add_out("ctl.restore", [dev, old, old],
                lambda d=dev, o=old: aqua_manager_case(
                    "d5", o, lambda m: m.restore(d), backup=o))
    for _ in range(8):
        dev = rng.choice(["d5", "leak"])
        old = valid_cfg(dev)
        backup = bytearray(old)
        for _ in range(10):
            backup[rng.randrange(len(backup))] ^= 0xFF
        bb = random_backup(backup)
        add_out("ctl.restore", [dev, old, bb],
                lambda d=dev, o=old, b=bb: aqua_manager_case(
                    dev, o, lambda m: m.restore(d), backup=b))

    # LEAKSHIELD: chi truong den duoc ghi; ap suat/che do/bom/... giu nguyen
    old = valid_cfg("leak")
    backup = bytearray(old)
    for off in (101, 102, 103, 111, 112, 113, 285, 286, 287, 288, 289, 290,
                291, 292, 293, 294, 295, 296, 311, 312, 313, 314, 315, 316,
                500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510):
        backup[off] ^= 0x5A
    ctl.set_report_crc(backup)
    backup = bytes(backup)
    add_out("ctl.restore", ["leak", old, backup],
            lambda o=old, b=backup: aqua_manager_case(
                "leak", o, lambda m: m.restore("leak"), backup=b))
    add_out("ctl._restore_writable", [old, backup, "leak"],
            lambda o=old, b=backup: ctl._restore_writable(o, b, "leak"))
    backup2 = bytearray(old)
    backup2[571] ^= 0x33
    for i in range(577, 644):
        backup2[i] ^= 0x11
    ctl.set_report_crc(backup2)
    backup2 = bytes(backup2)
    add_out("ctl.restore", ["leak", old, backup2],
            lambda o=old, b=backup2: aqua_manager_case(
                "leak", o, lambda m: m.restore("leak"), backup=b))
    add_out("ctl._restore_writable", [old, backup2, "leak"],
            lambda o=old, b=backup2: ctl._restore_writable(o, b, "leak"))
    for patch in ({"pressure": 100}, {"brightness": 50, "pressure": 100}):
        o = valid_cfg("leak")
        add_out("ctl.set_light", ["leak", patch, o],
                lambda p=patch, oo=o: aqua_manager_case(
                    "leak", oo, lambda m: m.set_light("leak", p)))


def random_backup(backup):
    b = bytearray(backup)
    ctl.set_report_crc(b)
    return bytes(b)


# ===========================================================================
# turzx/device.py (goi tin)
# ===========================================================================
def _tz_for_offset(off):
    if off == 0:
        return "UTC0"
    sign = "-" if off > 0 else "+"
    a = abs(off)
    h, rem = divmod(a, 3600)
    m, s = divmod(rem, 60)
    txt = f"UTC{sign}{h}"
    if m or s:
        txt += f":{m:02d}"
        if s:
            txt += f":{s:02d}"
    return txt


class OpenIn:
    def __init__(self):
        self.pending = "unset"

    def read(self, size, timeout=None):
        r = self.pending
        self.pending = "unset"
        if r == "unset" or r is None:
            raise TD.FakeUSBError("pipe error", errno=32)
        return r


class OpenOut:
    def __init__(self, replies):
        self.replies = list(replies)
        self.idx = 0
        self.writes = []
        self.ep_in = OpenIn()
        self.bEndpointAddress = 0x01

    def write(self, data, timeout=None):
        self.writes.append(bytes(data))
        r = self.replies[self.idx] if self.idx < len(self.replies) else None
        self.idx += 1
        self.ep_in.pending = r
        return len(data)


class OpenDev:
    def __init__(self, replies):
        self.ep_out = OpenOut(replies)
        self.ep_in = self.ep_out.ep_in
        self.ep_in.bEndpointAddress = 0x81
        self.configured = False
        self.disposed = False

    def set_configuration(self):
        self.configured = True

    def get_active_configuration(self):
        return TD.FakeConfig([self.ep_out, self.ep_in])


class CloseOut:
    def __init__(self, ok):
        self.ok = ok
        self.writes = []
        self.bEndpointAddress = 0x01

    def write(self, data, timeout=None):
        if not self.ok:
            raise TD.FakeUSBError("pipe error", errno=32)
        self.writes.append(bytes(data))
        return len(data)


def sync_reply(fw=b"turzx_0001_0015", ok=True, cmd=10, length=512):
    r = bytearray(length)
    if length:
        r[0] = cmd & 0xFF
    if length > 1:
        r[1] = 200 if ok else 0
    if length > 8:
        end = min(length, 8 + len(fw))
        r[8:end] = fw[:end - 8]
    return bytes(r)


def record_turzx():
    ts = tdev.ms_since_midnight(STAMP)

    # ---- ms_since_midnight
    offsets = [0, 60, -60, 3600, -3600, 5400, -5400, 7200, 19800, -19800,
               25200, -18000, 3600 * 14, -3600 * 12, -34200, 46800]
    try:
        for off in offsets:
            os.environ["TZ"] = _tz_for_offset(off)
            time.tzset()
            got = time.localtime(STAMP).tm_gmtoff
            if got != off:
                raise AssertionError(f"TZ {_tz_for_offset(off)} -> {got} != {off}")
            times = [STAMP, 0.0, -1.0, -0.5, -86400.0, STAMP + 0.123]
            times += [rng.uniform(-2e9, 2e9) for _ in range(3)]
            for now in times:
                add_out("turzx.ms_since_midnight", [now, off],
                        lambda n=now: tdev.ms_since_midnight(n))
            for _ in range(3):
                day = rng.randint(-900, 40000)
                local = rng.choice([0.0, 0.0005, 0.5, 86399.999,
                                    rng.uniform(0.0, 86399.9)])
                now = day * 86400 + local - off
                add_out("turzx.ms_since_midnight", [now, off],
                        lambda n=now: tdev.ms_since_midnight(n))
    finally:
        os.environ["TZ"] = "UTC0"
        time.tzset()

    # ---- packet
    cmds = [10, 14, 101, 102, 121, 122, 123, 0, 255, 256, -1, 1000, 65536, -256,
            0xDEADBEEF]
    stamps = [0, 1, -1, -2, 2**31, 2**32 - 1, 2**32, 2**32 + 5, -2**32,
              10**12, 1766000000, 86399999, -12345]
    pls = [b"", b"\x00", b"\x01", b"slv3tuzx", bytes(range(16)),
           bytes(range(256)), rbytes(300), rbytes(491), rbytes(492)]
    for i, cmd in enumerate(cmds):
        pl = pls[i % len(pls)]
        st = stamps[i % len(stamps)]
        add_out("turzx.packet", [cmd, pl, st],
                lambda c=cmd, p=pl, s=st: tdev.packet(c, p, timestamp_ms=s))
    for _ in range(30):
        cmd = rng.choice(cmds)
        pl = rbytes(rng.randint(0, 492))
        st = rng.choice(stamps)
        add_out("turzx.packet", [cmd, pl, st],
                lambda c=cmd, p=pl, s=st: tdev.packet(c, p, timestamp_ms=s))
    for pl in (rbytes(493), rbytes(500), rbytes(1000), b"x" * 493):
        add_out("turzx.packet", [101, pl, 0],
                lambda p=pl: tdev.packet(101, p, timestamp_ms=0))

    # ---- _quality_chain
    qs = [-5, 0, 1, 2, 39, 40, 41, 49, 50, 60, 70, 78, 80, 85, 86, 89, 90, 91,
          100, 101, 1000, 2**40, -2**40, 0.0, -0.5, 40.9, 89.999, 100.5,
          1.5, 2.5, float("nan"), float("inf"), float("-inf"), True, False,
          "0", "40", " 89 ", "1_0", "-5", "+7", "1.5", "", "nan", "abc", "1__0",
          None, [40], {"q": 40}, 39.999]
    for q in qs:
        add_out("turzx._quality_chain", [q], lambda qq=q: tdev._quality_chain(qq))

    # ---- _decode_firmware
    fws = [b"", b"\x00", b"turzx_0001_0015", b" turzx_0001_0015 ",
           b"\x00" * 100, b"abc\x00def", b"  abc  ", b"\xff\xfeabc",
           b"turzx_0001_0015\x00junk", b"a\tb\nc", bytes(range(64)),
           bytes(range(100)), b"\x80\x81  x  "]
    for fw in fws:
        for n in (0, 1, 7, 8, 9, 40, 63, 64, 65, 100, 512):
            r = bytearray(rbytes(n))
            if n > 8:
                take = min(len(fw), n - 8)
                r[8:8 + take] = fw[:take]
            add_out("turzx._decode_firmware", [bytes(r)],
                    lambda rr=bytes(r): tdev._decode_firmware(rr))
    for _ in range(25):
        r = bytearray(rbytes(rng.randint(0, 100)))
        if len(r) > 8:
            pos = rng.randint(8, len(r) - 1)
            r[pos:pos + 1] = b"\x00"
        add_out("turzx._decode_firmware", [bytes(r)],
                lambda rr=bytes(r): tdev._decode_firmware(rr))

    # ---- open
    def run_open(replies):
        dev = OpenDev(replies)
        screen = tdev.Screen(usb_module=TD.FakeUSB(dev), clock=lambda: STAMP)
        fw = screen.open()
        return {"writes": list(dev.ep_out.writes), "firmware": fw}

    good = sync_reply()
    seqs = [
        [good],
        [sync_reply(cmd=0, ok=True), good],
        [b"", good],
        [bytes([10]), good],
        [bytes([11, 200]), good],
        [good, good],
        [sync_reply(ok=False), good],
        [sync_reply(cmd=0, ok=False), good],
        [sync_reply(cmd=0), sync_reply(cmd=0), good],
        [sync_reply(cmd=0, ok=True)],
        [sync_reply(cmd=11, ok=True)],
        [sync_reply(cmd=11, ok=True), sync_reply(cmd=11, ok=True),
         sync_reply(cmd=11, ok=True)],
        [sync_reply(ok=False), sync_reply(ok=False), sync_reply(ok=False)],
        [b"\x00", b"\x00", b"\x00"],
        [sync_reply(fw=b"turzx_9999_9999")],
        [sync_reply(fw=b"  hi  ")],
        [sync_reply(fw=b"")],
        [sync_reply(fw=b"\xff\x80abc")],
        [None],
        [None, good],
        [sync_reply(cmd=0), None],
        [sync_reply(length=1), good],
        [sync_reply(length=2, cmd=10, ok=True)],
        [sync_reply(length=64, fw=b"turzx_0001_0015\x00xx")],
        [sync_reply(length=512, fw=b"turzx_0001_0015" + b"\x00" * 20)],
    ]
    for replies in seqs:
        add_out("turzx.open", [replies, ts],
                lambda rr=replies: run_open(rr))
    for _ in range(20):
        n = rng.randint(1, 3)
        reps = []
        for _ in range(n):
            kind = rng.choice(["good", "badcmd", "empty", "short", "badack",
                               "none", "other"])
            if kind == "good":
                reps.append(sync_reply(fw=b"turzx_0001_0015"))
            elif kind == "badcmd":
                reps.append(sync_reply(cmd=rng.choice([0, 11, 200]), ok=True))
            elif kind == "empty":
                reps.append(b"")
            elif kind == "short":
                reps.append(bytes([rng.choice([10, 11])]))
            elif kind == "badack":
                reps.append(sync_reply(ok=False))
            elif kind == "none":
                reps.append(None)
            else:
                reps.append(sync_reply(cmd=rng.choice([0, 10]), ok=rng.choice([True, False]),
                                       fw=b"turzx_0001_0015"))
        add_out("turzx.open", [reps, ts], lambda rr=reps: run_open(rr))

    # ---- brightness
    def run_brightness(level):
        dev = TD.FakeDevice()
        screen, _ = TD.make_screen(dev)
        screen.open()
        dev.ep_out.writes.clear()
        screen.brightness(level)
        return dev.ep_out.writes[-1]

    levels = [-5, 0, 1, 30, 50, 60, 61, 70, 99, 100, 101, 150, 255, 1000,
              2**40, -2**40, 0.0, 0.4, 0.6, 30.9, 60.5, 100.0, 100.9, 150.7,
              -0.9, 1.5, 2.5, float("nan"), float("inf"), float("-inf"), True,
              False, "0", "50", " 60 ", "1_0", "1.5", "", "nan", "abc", "+7",
              "-5", None, [50], {"v": 50}, "0_9"]
    for lv in levels:
        add_out("turzx.brightness", [lv, ts],
                lambda l=lv: run_brightness(l))
    for _ in range(12):
        lv = rng.choice([rng.randint(-10, 150), rng.uniform(-5, 120),
                         str(rng.randint(-10, 150))])
        add_out("turzx.brightness", [lv, ts], lambda l=lv: run_brightness(l))

    # ---- show_landscape (JPEG/PNG encoder gia)
    def run_show(blob, cmd, fmt, quality):
        dev = TD.FakeDevice()
        screen, _ = TD.make_screen(dev)
        screen.open()
        dev.ep_out.writes.clear()
        img = Image.new("RGB", (1280, 720), (10, 20, 30))
        old_jpeg = tdev.encode_jpeg
        old_frame = tdev.encode_frame
        def stub(*args, **kwargs):
            return cmd, struct.pack(">I", len(blob)), blob
        try:
            tdev.encode_jpeg = stub
            tdev.encode_frame = stub
            screen.show_landscape(img, fmt=fmt, quality=quality)
        finally:
            tdev.encode_jpeg = old_jpeg
            tdev.encode_frame = old_frame
        return dev.ep_out.writes[-1]

    show_cases = []
    for fmt in ("jpeg", "png", " PNG ", ""):
        for n in (0, 1, 100):
            show_cases.append((rbytes(n), 101 if (fmt is None or not fmt.strip() or fmt.strip().lower() == "jpeg") else 102, fmt, rng.choice([90, 85, 50, 10])))
    for _ in range(30):
        fmt = rng.choice(["jpeg", "png"])
        show_cases.append((rbytes(rng.randint(0, 500)), 101 if fmt == "jpeg" else 102,
                           fmt, rng.randint(1, 100)))
    for blob, cmd, fmt, q in show_cases:
        add_out("turzx.show_landscape", [blob, cmd, ts],
                lambda b=blob, c=cmd, f=fmt, qq=q: run_show(b, c, f, qq))

    # ---- feed
    def run_feed(chunk, last):
        panel = TD.FakePanel(depth=rng.randint(0, 255))
        screen = TD.make_panel_screen(panel)
        panel.ep_out.writes.clear()
        screen.feed(chunk, last=last)
        return {"writes": list(panel.ep_out.writes)}

    lasts = [True, False, 0, 1, 2, -1, "", "x", "0", None, [], [0], {}, {"a": 1},
             0.0, -0.0, 0.5, float("nan"), float("inf"), float("-inf")]
    chunks = [b"", b"\x01", b"\x00\x00\x00\x01abc", rbytes(10), rbytes(64)]
    for i, ch in enumerate(chunks):
        for _ in range(3):
            last = lasts[(i * 3 + rng.randrange(len(lasts))) % len(lasts)]
            panel_depth = rng.randint(0, 255)
            def run_feed_d(ch, last, depth):
                panel = TD.FakePanel(depth=depth)
                screen = TD.make_panel_screen(panel)
                panel.ep_out.writes.clear()
                screen.feed(ch, last=last)
                return {"writes": list(panel.ep_out.writes)}
            add_out("turzx.feed", [ch, last, ts],
                    lambda c=ch, l=last, d=panel_depth: run_feed_d(c, l, d))
    for _ in range(30):
        ch = rbytes(rng.randint(0, 64))
        last = rng.choice(lasts)
        depth = rng.randint(0, 255)
        def run_feed_d2(ch, last, depth):
            panel = TD.FakePanel(depth=depth)
            screen = TD.make_panel_screen(panel)
            panel.ep_out.writes.clear()
            screen.feed(ch, last=last)
            return {"writes": list(panel.ep_out.writes)}
        add_out("turzx.feed", [ch, last, ts],
                lambda c=ch, l=last, d=depth: run_feed_d2(c, l, d))
    # ---- stream_status / stop_stream
    tss = [0, 1, -1, 86399999, 1000, 123456, -123456, 2**31, 2**32, 10**12,
           ts, ts + 1, ts - 1]
    tss += [rng.randint(-10**9, 2 * 10**9) for _ in range(32)]
    def panel_screen(panel, clock):
        screen = tdev.Screen(usb_module=TD.FakeUSB(panel), clock=clock)
        screen.open()
        return screen

    for t in tss:
        eff = tdev.ms_since_midnight(float(t))
        def run_status(tt, ee):
            panel = TD.FakePanel(depth=rng.randint(0, 255))
            screen = panel_screen(panel, lambda: tt)
            panel.ep_out.writes.clear()
            screen.stream_status()
            return {"writes": list(panel.ep_out.writes)}
        add_out("turzx.stream_status", [eff], lambda tt=t, ee=eff: run_status(tt, ee))
        def run_stop(tt):
            panel = TD.FakePanel()
            screen = panel_screen(panel, lambda: tt)
            panel.ep_out.writes.clear()
            screen.stop_stream()
            return {"writes": list(panel.ep_out.writes)}
        add_out("turzx.stop_stream", [eff], lambda tt=t: run_stop(tt))
    for _ in range(10):
        depth = rng.randint(0, 255)
        tsec = float(rng.randint(-10**9, 2 * 10**9))
        eff = tdev.ms_since_midnight(tsec)
        def run_status_d(dep, tt):
            panel = TD.FakePanel(depth=dep)
            screen = panel_screen(panel, lambda: tt)
            panel.ep_out.writes.clear()
            screen.stream_status()
            return {"writes": list(panel.ep_out.writes)}
        add_out("turzx.stream_status", [eff],
                lambda d=depth, tt=tsec: run_status_d(d, tt))

    # ---- close
    close_cases = []
    for streaming in (True, False):
        for ep_open in (True, False):
            for write_ok in (True, False):
                close_cases.append((streaming, ep_open, write_ok, ts))
    for _ in range(30):
        close_cases.append((rng.choice([True, False]), rng.choice([True, False]),
                            rng.choice([True, False, True]), rng.choice(tss)))
    for streaming in (True, False):
        for _ in range(5):
            close_cases.append((streaming, True, True, rng.randint(-10**9, 2 * 10**9)))
    for streaming, ep_open, write_ok, t in close_cases:
        def run_close(st, eo, ok, tt):
            screen = tdev.Screen(usb_module=TD.FakeUSB(None), clock=lambda: STAMP)
            screen.streaming = st
            screen.dev = None
            if eo:
                out = CloseOut(ok)
                screen.ep_out = out
                screen.ep_in = TD.FakeEndpoint(0x81, reply=b"")
            else:
                out = None
                screen.ep_out = None
                screen.ep_in = None
            # clock co dinh STAMP; timestamp khong doi duoc, dung STAMP
            screen.close()
            return {"writes": list(out.writes) if out is not None else []}
        add_out("turzx.close", [streaming, ep_open, write_ok, ts],
                lambda s=streaming, e=ep_open, o=write_ok: run_close(s, e, o, ts))


# ===========================================================================
# turzx/quota.py
# ===========================================================================
class FakeStat:
    def __init__(self, mtime):
        self.st_mtime = mtime


class FakePath:
    def __init__(self, is_nt):
        self._join = ntpath.join if is_nt else posixpath.join

    def join(self, *parts):
        return self._join(*parts)

    def abspath(self, p):
        return p


class FakeOs:
    def __init__(self, is_nt, envdict, fs_map):
        self.name = "nt" if is_nt else "posix"
        self.environ = envdict
        self.path = FakePath(is_nt)
        self.fspath = os.fspath
        self._fs = fs_map

    def stat(self, path):
        e = self._fs.get(path) if self._fs is not None else None
        if e is not None and e.get("mtime") is not None:
            return FakeStat(e["mtime"])
        raise OSError("fake stat")


def _fake_open_factory(fs_map):
    def _open(path, mode="r", *args, **kwargs):
        e = fs_map.get(path) if fs_map is not None else None
        if e is not None and e.get("text") is not None:
            return io.StringIO(e["text"])
        raise OSError("fake open")
    return _open


_MISSING = object()


class QuotaEnv:
    def __init__(self, is_nt=False, env=None, fs_map=None, now_mono=0.0):
        self.is_nt = is_nt
        self.env = env or {}
        self.fs_map = fs_map or {}
        self.now_mono = now_mono
        self._saved = None

    def __enter__(self):
        self._saved = (tquota.os, tquota.time, getattr(tquota, "open", _MISSING))
        tquota.os = FakeOs(self.is_nt, dict(self.env), self.fs_map)
        tquota.time = types.SimpleNamespace(monotonic=lambda: self.now_mono)
        tquota.open = _fake_open_factory(self.fs_map)
        return self

    def __exit__(self, *exc):
        tquota.os, tquota.time, oldopen = self._saved
        if oldopen is _MISSING:
            try:
                delattr(tquota, "open")
            except AttributeError:
                pass
        else:
            tquota.open = oldopen
        return False


def q_env(comp, root):
    d = {}
    if comp is not None:
        d["COMPUTERNAME"] = comp
    if root is not None:
        d[tquota.STATE_ROOT_ENV] = root
    return d


def q_set_cache(cache_before):
    tquota._CACHE.clear()
    for k, e in (cache_before or {}).items():
        tquota._CACHE[k] = {"checked": e["checked"], "mtime": e["mtime"],
                            "doc": copy.deepcopy(e["doc"])}


def q_cache_after():
    return {k: {"checked": e["checked"], "mtime": e["mtime"], "doc": e["doc"]}
            for k, e in tquota._CACHE.items()}


def iso_dt(text):
    return datetime.fromisoformat(text.strip().replace("Z", "+00:00"))


def record_quota():
    # ---- state_roots
    roots_vals = [
        None, "", " ", ";", ";;", "root1", "'root1'", '"root1"', ' "root1" ',
        '"root1";root2', '"root1";"root1"', ' "a" ; "b" ', 'a;b;a;c', '""', '""""',
        '" a "', '"a;b"', '\\\\nas\\share\\quota-tray\\state',
        'Z:\\quota-tray\\state', '\\\\nas\\share\\x;Z:\\y', ' a ; ; b ;a ',
        '"\\\\nas\\share\\x";"Z:\\y"', '\troot\n', 'root\r', 'r1;r1;r1',
        '"r1";r2;"r1"', 'a;;b', ';;a;;', '"', '"""', 'x"y', '"x"y"',
        'đường;Dương', 'root with space', '"root with space"',
        ' "a;b" ; c ', 'A;a', 'a;A',
    ]
    for val in roots_vals:
        env = {} if val is None else {tquota.STATE_ROOT_ENV: val}
        def call_roots(env=env):
            with QuotaEnv(is_nt=False, env=env, fs_map={}, now_mono=0.0):
                return tquota.state_roots()
        add_out("quota.state_roots", [val], call_roots)
    for _ in range(10):
        parts = [rng.choice(["", " ", '"a"', "b", "'c'", "d d", ";", '"e;f"'])
                 for _ in range(rng.randint(1, 5))]
        val = ";".join(parts)
        env = {tquota.STATE_ROOT_ENV: val}
        def call_roots(env=env):
            with QuotaEnv(is_nt=False, env=env, fs_map={}, now_mono=0.0):
                return tquota.state_roots()
        add_out("quota.state_roots", [val], call_roots)

    # ---- _candidates / default_state_path / state_paths
    comps = [None, "", " ", "Test-PC", "test-pc", " Test-PC ", "TEST-pc ",
             "ÄPC", "\tPC\n", "123", "pc-name", "PC_name", "—"]
    rens = [None, "", "root1", 'C:\\q', 'C:\\q\\', 'Z:', 'Z:\\', '\\\\nas\\share\\q',
            '\\\\nas\\share\\q\\', '/posix/root', 'rel/root', '"C:\\q"',
            'C:\\q;D:\\r', ' C:\\q ; D:\\r ', 'C:\\;D:\\']
    cand_cases = []
    for _ in range(55):
        cand_cases.append((rng.choice([True, True, True, False]), rng.choice(comps),
                           rng.choice(rens)))
    for comp in comps[:6]:
        cand_cases.append((True, comp, "C:\\q"))
    for root in rens[:10]:
        cand_cases.append((True, "Test-PC", root))
    for is_nt, comp, root in cand_cases:
        env = q_env(comp, root)
        def call_cand(is_nt=is_nt, env=env):
            with QuotaEnv(is_nt=is_nt, env=env, fs_map={}, now_mono=0.0):
                return tquota._candidates()
        add_out("quota._candidates", [is_nt, comp, root], call_cand)
        def call_default(is_nt=is_nt, env=env):
            with QuotaEnv(is_nt=is_nt, env=env, fs_map={}, now_mono=0.0):
                return tquota.default_state_path()
        add_out("quota.default_state_path", [is_nt, comp, root], call_default)

    ovr = [None, "", " ", "/fake/state.json", "relative/state.json",
           "C:\\fake\\state.json", 0, 1, -1, True, False, 1.5, [], [1], {},
           {"a": 1}, "\t", "\n", "0", "False"]
    sp_cases = []
    for o in ovr:
        for is_nt, comp, root in [(True, "Test-PC", "C:\\q"),
                                  (True, "Test-PC", None), (False, "Test-PC", "C:\\q"),
                                  (True, None, "C:\\q;D:\\r")]:
            sp_cases.append((o, is_nt, comp, root))
    for _ in range(15):
        sp_cases.append((rng.choice(ovr[3:]), rng.choice([True, False]),
                         rng.choice(comps), rng.choice(rens)))
    for o, is_nt, comp, root in sp_cases:
        env = q_env(comp, root)
        def call_sp(o=o, is_nt=is_nt, env=env):
            with QuotaEnv(is_nt=is_nt, env=env, fs_map={}, now_mono=0.0):
                return tquota.state_paths(o)
        add_out("quota.state_paths", [o, is_nt, comp, root], call_sp)

    # ---- _read_doc
    def rec_read_doc(path, cache_before, now_mono, fs_map):
        def call():
            with QuotaEnv(is_nt=False, env={}, fs_map=fs_map, now_mono=now_mono):
                q_set_cache(cache_before)
                res = tquota._read_doc(path)
                return {"doc": res, "cache_after": q_cache_after()}
        add_out("quota._read_doc", [path, cache_before, now_mono, fs_map], call)

    P1 = "/quota-fake/state.json"
    P2 = "/quota-fake/other.json"
    docs = [{"saved_at": "2026-12-13T12:19:59+00:00"}, {"a": 1}, [], "x", 1,
            2.5, True, None, {"nested": [1, 2, {"z": 3}]}, {"a": 1.0}]
    for i, doc in enumerate(docs):
        text = json.dumps(doc, ensure_ascii=False)
        fs = {P1: {"mtime": 10.0 + i, "text": text}}
        rec_read_doc(P1, {}, 100.0 + i, fs)
    for text in ["", "   ", "{hong", "{\"a\":}", "null", "true", "1.5", "\"str\"",
                 "[1,2,3]"]:
        fs = {P1: {"mtime": 5.0, "text": text}}
        rec_read_doc(P1, {}, 20.0, fs)
    # TTL / mtime cache
    for checked, mtime_c, doc_c, now, mtime_f, text_f in [
        (100.0, 50.0, {"cached": True}, 120.0, 50.0, '{"fresh": true}'),
        (100.0, 50.0, {"cached": True}, 130.0, 50.0, '{"fresh": true}'),
        (100.0, 50.0, {"cached": True}, 130.001, 50.0, '{"fresh": true}'),
        (100.0, 50.0, {"cached": True}, 130.0, 51.0, '{"fresh": true}'),
        (100.0, None, {"cached": True}, 120.0, 50.0, '{"fresh": true}'),
        (100.0, 50.0, None, 120.0, 50.0, '{"fresh": true}'),
        (100.0, 50.0, [], 129.999, 50.0, '{"fresh": true}'),
        (100.0, 50.0, "s", 99.0, 50.0, '{"fresh": true}'),
        (100.001, 50.0, {"cached": True}, 130.0, 50.0, '{"fresh": true}'),
        (100.0, 10.0, {"cached": True}, 130.0, 10.0, None),
        (100.0, 10.0, {"cached": True}, 130.0, None, '{"x": 1}'),
        (float("nan"), 50.0, {"cached": True}, 100.0, 50.0, '{"x": 1}'),
        (100.0, float("nan"), {"cached": True}, 100.0, float("nan"), '{"x": 1}'),
        (100.0, 50.0, {"cached": True}, float("nan"), 50.0, '{"x": 1}'),
        (100.0, 50.0, {"cached": True}, 100.0 + 30.0, 50.0, '{"x": 1}'),
    ]:
        fs = {P1: {"mtime": mtime_f, "text": text_f}}
        cb = {P1: {"checked": checked, "mtime": mtime_c, "doc": doc_c}}
        rec_read_doc(P1, cb, now, fs)
    fs = {P1: {"mtime": 1.0, "text": '{"a":1}'}, P2: {"mtime": 2.0, "text": '{"b":2}'}}
    for path in (P1, P2, "/quota-fake/missing.json"):
        for cb in [
            {},
            {P1: {"checked": 0.0, "mtime": 1.0, "doc": {"c": 1}}},
            {P2: {"checked": 0.0, "mtime": 2.0, "doc": {"c": 2}},
             P1: {"checked": 0.0, "mtime": 1.0, "doc": {"c": 1}}},
            {P1: {"checked": 0.0, "mtime": 9.0, "doc": {"c": 1}}},
        ]:
            rec_read_doc(path, cb, 10.0, fs)
    for _ in range(14):
        p = rng.choice([P1, P2, "/quota-fake/x/y.json"])
        mtime = rng.choice([None, 1.0, 2.5, 10.0, float("nan")])
        text = rng.choice([None, '{"v": 1}', "[1]", "null", "{bad", "",
                           json.dumps({"n": rng.randint(0, 9)})])
        fs = {p: {"mtime": mtime, "text": text}} if rng.random() < 0.8 else {}
        now = rng.choice([0.0, 10.0, 29.999, 30.0, 30.001, 100.0,
                          float("nan"), -5.0])
        cb = {}
        if rng.random() < 0.6:
            cb = {p: {"checked": rng.choice([0.0, 10.0, 20.0, -1.0, float("nan")]),
                      "mtime": rng.choice([None, 1.0, 2.5, 10.0, float("nan")]),
                      "doc": rng.choice([None, {"cached": True}, [], 1, "s"])}}
            if rng.random() < 0.3:
                cb["/quota-fake/zzz.json"] = {"checked": 1.0, "mtime": 2.0, "doc": {"z": 0}}
        rec_read_doc(p, cb, now, fs)

    # ---- load (bien moi truong + bad file + cache)
    def rec_load(path_val, now_iso, is_nt, comp, root, cache_before, now_mono, fs_map):
        now_dt = iso_dt(now_iso)
        env = q_env(comp, root)
        def call():
            with QuotaEnv(is_nt=is_nt, env=env, fs_map=fs_map, now_mono=now_mono):
                q_set_cache(cache_before)
                res = tquota.load(path_val, now=now_dt)
                return {"result": res, "cache_after": q_cache_after()}
        add_out("quota.load", [path_val, now_dt, is_nt, comp, root, cache_before,
                              now_mono, fs_map], call)

    def quota_doc(saved_at, pools=None, claude=None, extra=None):
        doc = {}
        if saved_at is not None:
            doc["saved_at"] = saved_at
        if claude is not None:
            doc["claude"] = claude
        doc["quota"] = {"fetched_at": saved_at, "error": None,
                        "data": {"pools": pools or []}}
        if extra:
            doc.update(extra)
        return doc

    def c_section(buckets=None, logged_in=True, verdict=None):
        return {"fetched_at": "2026-12-13T12:19:58+00:00", "error": None,
                "data": {"logged_in": logged_in, "buckets": buckets or [],
                         "verdict": verdict}}

    def c_bucket(left=50.0, label="5h", reset="2026-12-13T14:20:00+00:00", verdict=None):
        return {"label": label, "left": left, "reset": reset, "verdict": verdict}

    def m_pool(pid, buckets):
        return {"id": pid, "buckets": buckets}

    def m_bucket(window="5h", remaining=0.9, reset="2026-12-13T14:20:00+00:00",
                 verdict="ổn"):
        return {"window": window, "remaining": remaining, "reset": reset,
                "verdict": verdict}

    now_options = ["2026-12-13T12:25:00+00:00", "2026-12-13T12:25:00",
                   "2026-12-13T19:25:00+07:00", "2026-12-13T07:25:00-05:00",
                   "2026-12-13T12:34:59+00:00", "2026-12-13T12:35:00+00:00",
                   "2026-12-13T12:35:00.000001+00:00", "2026-12-13T12:34:59.999999+00:00"]
    base_doc = quota_doc("2026-12-13T12:19:59+00:00",
                         pools=[m_pool("gemini", [m_bucket(remaining=0.9)]),
                                m_pool("opencode-go", [m_bucket(window="rolling",
                                                                 remaining=0.5)]),
                                m_pool("ag-claude-gpt", [m_bucket()])],
                         claude=c_section([c_bucket(left=54.0),
                                           c_bucket(label="tuần", left=64.0)]))
    base_text = json.dumps(base_doc, ensure_ascii=False)
    for now in now_options:
        fs = {P1: {"mtime": 10.0, "text": base_text}}
        rec_load(P1, now, True, "PC", None, {}, 100.0, fs)
    # stale boundaries
    for saved in ["2026-12-13T12:19:59+00:00", "2026-12-13T12:19:59.500000+00:00",
                  "2026-12-13T12:19:59Z", "2026-12-13T12:19:59",
                  "2026-12-13T19:19:59+07:00", "2026-12-13T07:19:59-05:00",
                  "2026-12-13", "2019-12-13T12:19:59+00:00", "2027-01-01T00:00:00Z",
                  "2026-12-13T12:20:00.000001+00:00", "2026-02-30T00:00:00", "hôm qua",
                  "", "   ", 123, None, True, [], {}, "0001-01-01T00:00:00+07:00",
                  "9999-12-31T23:59:59-05:00"]:
        doc = quota_doc(saved,
                        pools=[m_pool("gemini", [m_bucket(remaining="87.5%")])])
        fs = {P1: {"mtime": 10.0, "text": json.dumps(doc, ensure_ascii=False)}}
        rec_load(P1, rng.choice(now_options), True, "PC", None, {}, 100.0, fs)
    # missing/invalid files & fallback
    for text in [None, "", "{hong", "null", "[]", "\"x\"", "123", "true",
                 "{\"saved_at\": 1, \"quota\": 5}",
                 json.dumps(quota_doc("2026-12-13T12:19:59+00:00")),
                 json.dumps({"saved_at": "2026-12-13T12:19:59+00:00", "quota": {"data": {"pools": []}}}),
                 json.dumps({"saved_at": 5}),
                 json.dumps({"claude": 5})]:
        fs = {P1: {"mtime": 10.0, "text": text}} if text is not None else {}
        rec_load(P1, "2026-12-13T12:25:00+00:00", True, "PC", None, {}, 100.0, fs)
    # path falsy -> env roots
    root_env = "C:\\q1;C:\\q2"
    env = q_env("Test-PC", root_env)
    cand1 = ntpath.join("C:\\q1", "test-pc", "state.json")
    cand2 = ntpath.join("C:\\q2", "test-pc", "state.json")
    fs_cases = [
        {cand2: {"mtime": 10.0, "text": base_text}},
        {cand1: {"mtime": 10.0, "text": base_text}},
        {cand1: {"mtime": 10.0, "text": "{bad"},
         cand2: {"mtime": 11.0, "text": base_text}},
        {cand1: {"mtime": 10.0, "text": "[]"},
         cand2: {"mtime": 11.0, "text": base_text}},
        {cand1: {"mtime": 10.0, "text": json.dumps(quota_doc("0001-01-01T00:00:00+07:00"))},
         cand2: {"mtime": 11.0, "text": base_text}},
        {cand1: {"mtime": 10.0, "text": None},
         cand2: {"mtime": 11.0, "text": base_text}},
        {},
    ]
    for fs in fs_cases:
        for path_val in (None, "", 0, False, []):
            rec_load(path_val, "2026-12-13T12:25:00+00:00", True, "Test-PC", root_env,
                     {}, 100.0, fs)
    for path_val in (123, 1.5, True, ["/x"], {"a": 1}, "\t"):
        rec_load(path_val, "2026-12-13T12:25:00+00:00", True, "Test-PC", root_env,
                 {}, 100.0, {cand1: {"mtime": 10.0, "text": base_text}})
    for is_nt, comp, root in [(False, "Test-PC", root_env), (True, None, root_env),
                              (True, "", root_env), (True, "Test-PC", None),
                              (True, "Test-PC", ""), (True, " Test-PC ", ""),
                              (True, "Test-PC", ";"), (True, "Test-PC", "C:\\q1;C:\\q1")]:
        rec_load(None, "2026-12-13T12:25:00+00:00", is_nt, comp, root, {}, 100.0,
                 {cand1: {"mtime": 10.0, "text": base_text}, cand2: {"mtime": 10.0, "text": base_text}})
    # cache_before cases
    for cb, mono in [
        ({P1: {"checked": 90.0, "mtime": 10.0, "doc": base_doc}}, 100.0),
        ({P1: {"checked": 90.0, "mtime": 10.0, "doc": {"saved_at": "2026-12-13T12:19:59+00:00"}}}, 100.0),
        ({P1: {"checked": 40.0, "mtime": 10.0, "doc": [1, 2]}}, 100.0),
        ({P1: {"checked": 100.0, "mtime": 10.0, "doc": base_doc}}, 100.0),
        ({P1: {"checked": 100.0, "mtime": 10.0, "doc": None}}, 100.0),
        ({P1: {"checked": 80.0, "mtime": 1.0, "doc": {"saved_at": "2026-12-13T12:19:59+00:00"}}}, 100.0),
        ({P1: {"checked": float("nan"), "mtime": 10.0, "doc": base_doc}}, 100.0),
        ({P1: {"checked": 90.0, "mtime": 10.0, "doc": base_doc}}, float("nan")),
    ]:
        fs = {P1: {"mtime": 10.0, "text": base_text}}
        rec_load(P1, "2026-12-13T12:25:00+00:00", True, "PC", None, cb, mono, fs)
    # random load
    for _ in range(15):
        doc = rng.choice([
            quota_doc(rng.choice(["2026-12-13T12:19:59+00:00", "2026-12-13T12:00:00Z",
                                  "2026-12-13T12:30:00+00:00", "bad", None]),
                      pools=[m_pool(rng.choice(["gemini", "opencode-go", "x", None]),
                                    [m_bucket(remaining=rng.choice([0.9, 1.0, 42, "9%", None]))])]),
            {"quota": {"data": {"pools": []}}},
            {"saved_at": "2026-12-13T12:20:00+00:00"},
        ])
        text = json.dumps(doc, ensure_ascii=False)
        fs = {P1: {"mtime": rng.choice([1.0, 2.0, 10.0]), "text": text}}
        rec_load(P1, rng.choice(now_options), True, "PC", None, {}, rng.uniform(0, 200), fs)

    # ---- _parse_dt (ISO 8601)
    dt_vals = [
        "2026-12-13T12:19:59+00:00", "2026-12-13T12:19:59Z",
        "2026-12-13 12:19:59", "2026-12-13", "20261213T121959Z",
        "2026-12-13T12", "2026-12-13T12:19", "2026-12-13T12:19:59.123456789",
        "2026-12-13T12:19:59,5", "2026-12-13T12:19:59+07",
        "2026-12-13T12:19:59+0700", "2026-12-13T12:19:59+07:00:30.5",
        "2026-12-13T12:19:59-05:30", "2026-12-13x12:19:59",
        "2026-12-13t12:19:59", "2026-12-13T24:00:00", "2026-13-01T00:00:00",
        "2026-02-29T00:00:00", "2024-02-29T00:00:00", "2026-W50-7T00:00:00",
        "2026W507T000000", "2026-12-13T12:19:59.", "2026-12-13T12:19:59+00:00:00",
        "2026-12-13T12:19:59+00:00:00.1234567", "2026-12-13T12:19:59.123",
        "2026-12-13T12:19:59.1234567Z", "2026-12-13T12:19:59Zx",
        " 2026-12-13T12:19:59Z ", "2026-12-13T12:19:59+00:00Z",
        "2026-12-13T121959", "2026-12-13T12:19:59.123456789012345",
        "0000-01-01", "0001-01-01T00:00:00Z", "9999-12-31T23:59:59Z",
        "0001-01-01T00:00:00+07:00", "9999-12-31T23:59:59-05:00",
        "9999-12-31T23:59:59+14:00", "2026-12-13T12:19:60",
        "2026-12-13T12:60:00", "2026-12-13T12:19:59+24:00",
        "2026-12-13T12:19:59-24:00", "2026-12-13T12:19:59+23:59",
        "2026-12-13T12:19:59-23:59", "2026-12-13T12:19:59+23:60",
        "2026-12-13T12:19:59+00:60", "2026-12-13T12:19:59+00:00:60",
        "2026-12-13T12:19:59+00:00:00.999999999",
        "2026-12-13T12:19:59.000001", "2026-12-13T12:19:59.9999999",
        "2026-12-13T12:19:59,123456", "2026-12-13T12:19:59,000001",
        "2026-12-13T12:19:59.5+01:00", "2026-12-13T12:19:59.5-01:00",
        "2026-12-13T12:19:59+01:00:00.5", "2026-12-13T12:19:59+010000",
        "2026-12-13T12:19:59+01", "20261213T121959", "20261213",
        "20261213 121959", "2026-12-13T121959.123", "2026-W50",
        "2026-W50-7", "2026W507", "2026-W53-1", "2026-W53-7", "2026-W01-1",
        "2024-W53-1", "2026-W00-1", "2026-W54-1", "2026-W50-8", "2026-W50-0",
        "2026-12-32", "2026-12-00", "2026-00-01", "2026-1-1", "26-12-13",
        "2026-12-13T", "2026-12-13T12:19:59+", "2026-12-13T12:19:59-",
        "", "   ", "hôm qua", "Z", "2026-12-13Z", "2026-12-13T12Z",
        "2026-12-13T12:19Z", "2026-12-13T12:19:59ZZ",
        None, 123, True, [], {}, 1.5, b"2026-12-13T12:19:59Z",
        "2026-12-13T12:19:59\u00a0", "\u00a02026-12-13T12:19:59Z\n",
    ]
    for _ in range(25):
        y = rng.randint(1900, 2100)
        mo = rng.randint(1, 12)
        da = rng.randint(1, 28)
        form = rng.choice(["ext", "basic"])
        tim = rng.choice(["", "T", " ", "x"])
        hh = rng.randint(0, 23)
        mi = rng.randint(0, 59)
        ss = rng.randint(0, 59)
        tfmt = rng.choice(["hm", "hms", "hmsf", "hms,frac", "hmsZ", "hms+",
                           "hms-"])
        if tfmt == "hm":
            tm = f"{hh:02d}:{mi:02d}"
        elif tfmt == "hms":
            tm = f"{hh:02d}:{mi:02d}:{ss:02d}"
        elif tfmt == "hmsf":
            tm = f"{hh:02d}:{mi:02d}:{ss:02d}.{rng.randint(0, 999999):06d}"
        elif tfmt == "hms,frac":
            tm = f"{hh:02d}:{mi:02d}:{ss:02d},{rng.randint(0, 999):03d}"
        elif tfmt == "hmsZ":
            tm = f"{hh:02d}:{mi:02d}:{ss:02d}Z"
        elif tfmt == "hms+":
            tm = f"{hh:02d}:{mi:02d}:{ss:02d}+{rng.randint(0, 12):02d}:{rng.randint(0, 59):02d}"
        else:
            tm = f"{hh:02d}:{mi:02d}:{ss:02d}-{rng.randint(0, 12):02d}:{rng.randint(0, 59):02d}"
        if form == "ext":
            ds = f"{y:04d}-{mo:02d}-{da:02d}"
        else:
            ds = f"{y:04d}{mo:02d}{da:02d}"
            tm = tm.replace(":", "")
        s = ds + (tim + tm if tim else "")
        dt_vals.append(s)
    for v in dt_vals:
        add_out("quota._parse_dt", [v], lambda vv=v: tquota._parse_dt(vv))

    # ---- _is_stale
    now_list = ["2026-12-13T12:25:00+00:00", "2026-12-13T12:25:00",
                "2026-12-13T19:25:00+07:00", "2026-12-13T07:25:00-05:00",
                "2026-12-13T12:34:59+00:00", "2026-12-13T12:35:00+00:00",
                "2026-12-13T12:35:00.000001+00:00", "2026-12-13T12:34:59.999999+00:00",
                "1970-01-01T00:00:00Z", "9999-12-31T23:59:59Z",
                "0001-01-01T00:00:00Z"]
    saved_list = ["2026-12-13T12:19:59+00:00", "2026-12-13T12:19:59.500000+00:00",
                  "2026-12-13T12:19:59Z", "2026-12-13T12:19:59",
                  "2026-12-13T19:19:59+07:00", "2026-12-13T07:19:59-05:00",
                  "2026-12-13", "2019-12-13T12:19:59+00:00",
                  "2027-01-01T00:00:00Z", "2026-12-13T12:20:00.000001+00:00",
                  "2026-02-30T00:00:00", "hôm qua", "", "   ", 123, None, True, [],
                  {}, "0001-01-01T00:00:00+07:00", "9999-12-31T23:59:59-05:00",
                  "2026-12-13T12:10:00+00:00", "2026-12-13T12:20:00+00:00"]
    for i, saved in enumerate(saved_list):
        now_iso = now_list[i % len(now_list)]
        now_dt = iso_dt(now_iso)
        add_out("quota._is_stale", [saved, now_dt],
                lambda s=saved, n=now_dt: tquota._is_stale(s, n))
    for _ in range(25):
        saved = rng.choice(saved_list[:22] + ["2026-12-13T12:0%d:00+00:00" % rng.randint(0, 9)])
        now_iso = rng.choice(now_list[:8])
        now_dt = iso_dt(now_iso)
        add_out("quota._is_stale", [saved, now_dt],
                lambda s=saved, n=now_dt: tquota._is_stale(s, n))

    # ---- _build
    def q_build_call(doc, now_dt):
        return lambda: tquota._build(doc, now_dt)

    for doc in [None, [], "x", 1, True, 1.5, {}, {"saved_at": "2026-12-13T12:19:59+00:00"},
                {"claude": c_section([c_bucket()])},
                {"quota": {"data": {"pools": [m_pool("gemini", [m_bucket()])]}}},
                base_doc,
                {"saved_at": "0001-01-01T00:00:00+07:00"},
                {"saved_at": "2026-12-13T12:19:59+00:00", "claude": 5, "quota": 5},
                {"saved_at": "hôm qua"},
                {"saved_at": None},
                {"saved_at": "2026-12-13T12:19:59+00:00",
                 "quota": {"data": {"pools": [{"id": "gemini", "buckets": []}]}}},
                {"saved_at": "2026-12-13T12:19:59+00:00", "claude": {"data": {"buckets": [{"left": 50}]}}},
                {"saved_at": "2026-12-13T12:19:59+00:00", "claude": {"data": {"logged_in": False, "buckets": [{"left": 50}]}}},
                {"saved_at": "2026-12-13T12:19:59+00:00", "quota": {"data": {"pools": [{"id": 5, "buckets": []}]}}},
                {"saved_at": "2026-12-13T12:25:00+00:00", "quota": None, "claude": None},
                {"saved_at": "2026-12-13T12:34:59+00:00", "claude": c_section([])}]:
        now_dt = iso_dt("2026-12-13T12:25:00+00:00")
        add_out("quota._build", [doc, now_dt],
                lambda d=doc, n=now_dt: tquota._build(d, n))
    for _ in range(25):
        doc = rng.choice([
            quota_doc(rng.choice(["2026-12-13T12:19:59+00:00", "2026-12-13T12:00:00Z",
                                  "bad", None, 5]),
                      pools=[m_pool(rng.choice(["gemini", "opencode-go", "x", None, 5]),
                                    [m_bucket(remaining=rng.choice([0.9, 1.0, 10, "50%", nan_val()]))
                                     for _ in range(rng.randint(0, 3))])],
                      claude=rng.choice([None, c_section([c_bucket(left=rng.choice([0, 100, 150, "5%", None]))]),
                                         5, c_section([], logged_in=False)])),
            {"saved_at": rng.choice(["2026-12-13T12:19:59+00:00", "hôm qua", None]),
             "quota": rng.choice([{"data": {"pools": []}}, {"data": 5}, None]),
             "claude": rng.choice([5, {"data": {}}, {"data": {"buckets": "x"}}])},
        ])
        now_dt = iso_dt(rng.choice(now_options))
        add_out("quota._build", [doc, now_dt],
                lambda d=doc, n=now_dt: tquota._build(d, n))

    # ---- _claude_pool
    cp = [None, 5, "x", [], {}, {"data": None}, {"data": 5}, {"data": []},
          {"data": {}}, {"data": {"logged_in": False}},
          {"data": {"logged_in": False, "buckets": [c_bucket()]}},
          {"data": {"logged_in": 0, "buckets": [c_bucket()]}},
          {"data": {"logged_in": None, "buckets": [c_bucket()]}},
          {"data": {"logged_in": True, "buckets": []}},
          {"data": {"logged_in": True, "buckets": "x"}},
          {"data": {"logged_in": True, "buckets": [5, None, "x", []]}},
          {"data": {"logged_in": True, "buckets": [c_bucket()], "verdict": "CAO"}},
          {"data": {"logged_in": True, "buckets": [c_bucket(verdict="THẤP")],
                    "verdict": "CAO"}},
          {"data": {"logged_in": True, "buckets": [{"left": "50%"}]}},
          {"data": {"logged_in": True, "buckets": [{"left": None, "label": None}]}},
          {"data": {"logged_in": True,
                    "buckets": [{"label": 0, "window": "tuần", "left": True,
                                 "reset": "r", "verdict": ""}]}},
          {"error": "401 hết hạn", "data": {"logged_in": True, "buckets": []}},
          {"error": "timeout", "data": {"logged_in": True,
                                         "buckets": [c_bucket(left=20.0)]}},
          {"data": {"logged_in": True, "buckets": [
              {"label": "5h", "left": float("nan"), "reset": 5, "verdict": []},
              {"label": "tuần", "left": float("inf"), "reset": "", "verdict": "ổn"},
              {"label": "tháng", "left": -3, "reset": None}]}}]
    for _ in range(20):
        n = rng.randint(0, 4)
        buckets = []
        for _ in range(n):
            buckets.append(rng.choice([
                c_bucket(left=rng.choice([0, 54, 54.5, 150, -5, "64%", None, float("nan"), "x"])),
                {"label": rng.choice(["5h", "tuần", "tuan", None, 0]),
                 "left": rng.choice([10, "20", 0.5]), "reset": rng.choice([None, "r", 5])},
                rng.choice([None, 5, "x", []]),
            ]))
        section = rng.choice([
            {"data": {"logged_in": rng.choice([True, False, 0, None]),
                      "buckets": buckets,
                      "verdict": rng.choice([None, "THẤP", "", 0, 5])}},
            {"data": rng.choice([None, 5, [], {"buckets": buckets}])},
        ])
        cp.append(section)
    for section in cp:
        add_out("quota._claude_pool", [section],
                lambda s=section: tquota._claude_pool(s))

    # ---- _meta_pool
    mp = []
    for section in [None, 5, "x", [], {}, {"data": None}, {"data": 5},
                    {"data": {}}, {"data": {"pools": None}},
                    {"data": {"pools": []}},
                    {"data": {"pools": "x"}}]:
        mp.append((section, "gemini", "Gemini"))
        mp.append((section, "opencode", "DeepSeek"))
    ids = ["chatgpt", "chatgpt-business", "gemini", "opencode-go", "opencode", "Gemini", "OPENCODE-GO", None, 0,
           1, True, False, "", " gemini", "gemini ", ["gemini"], {"a": "gemini"},
           1.0, 1.5, -0.0]
    for pid in ids:
        section = {"data": {"pools": [{"id": pid,
                                       "buckets": [m_bucket(remaining=0.9)]}]}}
        for pool_id in ("chatgpt", "chatgptbiz", "gemini", "opencode", "x", ""):
            mp.append((section, pool_id, "Tên"))
    # first matching pool with empty buckets -> None luon
    mp.append(({"data": {"pools": [{"id": "gemini", "buckets": []},
                                   {"id": "gemini", "buckets": [m_bucket()]}]}},
               "gemini", "Gemini"))
    mp.append(({"data": {"pools": [{"id": "opencode-go", "buckets": "x"},
                                   {"id": "opencode-go", "buckets": [m_bucket()]}]}},
               "opencode", "DeepSeek"))
    mp.append(({"data": {"pools": [5, None, "x", [], {"id": None},
                                   {"id": "opencode-go", "buckets": [m_bucket()]}]}},
               "opencode", "DeepSeek"))
    buckets_vals = [None, 0.0, 1.0, 1.01, -0.4, 150, "90%", "0,9", " 1_0 ",
                    "nan", "inf", float("nan"), float("inf"), float("-inf"),
                    True, False, None, [], {}, 0, 100, 101]
    for val in buckets_vals:
        section = {"data": {"pools": [{"id": "gemini",
                                       "buckets": [{"window": "5h", "remaining": val,
                                                    "reset": "r", "verdict": "ổn"}]}]}}
        mp.append((section, "gemini", "Gemini"))
    for _ in range(15):
        pools = []
        for _ in range(rng.randint(0, 3)):
            pools.append(rng.choice([
                {"id": rng.choice(ids), "buckets": [
                    {"window": rng.choice(["5h", "weekly", "tuần", None]),
                     "remaining": rng.choice(buckets_vals),
                     "reset": rng.choice([None, "r", 0]),
                     "verdict": rng.choice([None, "", "DƯ", 5])}
                    for _ in range(rng.randint(0, 2))]},
                rng.choice([None, 5, "x", []]),
            ]))
        mp.append(({"data": {"pools": pools}},
                   rng.choice(["gemini", "opencode", "x"]), "DeepSeek"))
    for section, pool_id, name in mp:
        add_out("quota._meta_pool", [section, pool_id, name],
                lambda s=section, p=pool_id, n=name: tquota._meta_pool(s, p, n))

    # ---- _bucket
    bk = []
    for item in [None, 5, "x", [], [1], {}, {"label": "5h"},
                 {"window": "weekly"}, {"label": "5h", "window": "weekly"},
                 {"label": None, "window": "tuần"}, {"label": "", "window": "tuần"},
                 {"label": 0, "window": "tuần"}, {"label": False, "window": "tuần"},
                 {"label": " ", "window": "tuần"}, {"label": [], "window": "tuần"},
                 {"label": "5h", "left": 50}, {"label": "5h", "left": "50%"},
                 {"label": "5h", "left": "0,5", "reset": ""},
                 {"label": "5h", "left": 0.5, "reset": 0, "verdict": ""},
                 {"label": "5h", "left": True, "reset": "2026-01-01",
                  "verdict": "OK"}, {"label": "5h", "left": None, "reset": None,
                                     "verdict": None}]:
        bk.append((item, "left", False, None))
        bk.append((item, "remaining", True, "CAO"))
    lefts = [None, 0, 0.0, 0.5, 1.0, 1.01, 50, 100, 101, -1, -0.4, "50%", "0,5",
             " 1_0 ", "nan", "inf", "-inf", float("nan"), float("inf"),
             float("-inf"), True, False, [], {}, "", "abc", "1,2,3", "%", -0.0]
    for val in lefts:
        bk.append(({"label": "5h", "left": val, "remaining": val,
                    "reset": "r", "verdict": "ổn"}, "left", False, None))
        bk.append(({"window": "tuần", "left": val, "remaining": val},
                   "remaining", True, "THẤP"))
    for fb in [None, "CAO", "", 0, 5, False, [], {}]:
        bk.append(({"label": "5h", "left": 50, "verdict": None}, "left", False, fb))
        bk.append(({"label": "5h", "left": 50, "verdict": "RIÊNG"},
                   "left", False, fb))
    for lk in ("left", "remaining", "other", "", "LEFT"):
        bk.append(({"label": "5h", "left": 10, "remaining": 0.5}, lk, False, None))
    for _ in range(15):
        item = {"label": rng.choice(["5h", "tuần", "weekly", None, "", 0, "x"]),
                "window": rng.choice(["5h", "tuần", "tháng", None, 5]),
                rng.choice(["left", "remaining"]): rng.choice(lefts),
                "reset": rng.choice([None, "", "r", "2026-01-01", 0, False, [], "0"]),
                "verdict": rng.choice([None, "", "OK", 0, False, [], "0"])}
        bk.append((item, rng.choice(["left", "remaining"]), rng.choice([True, False]),
                   rng.choice([None, "CAO", "", 0, False])))
    for item, lk, pct, fb in bk:
        add_out("quota._bucket", [item, lk, pct, fb],
                lambda i=item, k=lk, p=pct, f=fb: tquota._bucket(
                    i, left_key=k, percent_from_fraction=p, fallback_verdict=f))

    # ---- _map_label
    labels = [None, 5, True, 1.5, [], {}, ["5h"], "", " ", "5h", "5H", " 5h ",
              "rolling", "ROLLING", "tuần", "Tuần", "TUẦN", "tuan", "Tuan",
              "weekly", "Weekly", "tháng", "Tháng", "thang", "monthly",
              "Monthly", " daily ", "5h ", "\t5h\n", "tuầnn", "tuan ", "tháng",
              "TháNg", "monTHly", "5h5h", "5 h", "𝕥uần", "TừAn", "THÁNG",
              "rolling\t", "\u00a0rolling\u00a0"]
    for _ in range(8):
        labels.append(rng.choice(labels))
    for v in labels:
        add_out("quota._map_label", [v], lambda vv=v: tquota._map_label(vv))

    # ---- _left
    left_vals = [0, 0.0, -0.0, 1, 1.0, 1.0000001, 0.5, -0.4, 100, 140, -5,
                 float("nan"), float("inf"), float("-inf"), "0.5", "50",
                 " 0,42 ", "90%", "1_0", "nan", "inf", "-inf", "", " ", "abc",
                 "1,2,3", "%", " 1,5 % ", "50%", "100%", "0%", "1 000", True,
                 False, None, [], {}, [1], -1, 101, 0.0001, 1e-300, 2.5]
    for v in left_vals:
        for pct in (False, True):
            add_out("quota._left", [v, pct],
                    lambda vv=v, p=pct: tquota._left(vv, p))

    # ---- _to_float
    tf_vals = [True, False, None, 0, 1, -5, 50, 100, 140, float("nan"),
               float("inf"), float("-inf"), -0.0, 0.5, -0.4, 2**53 + 1,
               "", " ", "1", " 1.5 ", "\t2\n", "1_000", "1__0", "_1", "1_",
               "nan", "NaN", "-inf", "+Infinity", "1e3", "0x10", "1,5", "1%",
               " 50% ", "0,42", "1,2,3", "%", ",", "1,", ",5", "1 000",
               "1\u00a0000", "+5", "-0", ".5", "5.", "abc", "٢", [1], [],
               {"a": 1}, {}, (), (1,), "\u2212 5", "0.0", "-0.0", "1e-3",
               "1e309"]
    for v in tf_vals:
        add_out("quota._to_float", [v], lambda vv=v: tquota._to_float(vv))

    # ---- _clamp
    cl_vals = [-5, 0, 1, 50, 100, 150, 0.0, -0.0, 0.5, 50.5, 99.9, 100.0,
               100.1, -0.1, float("nan"), float("inf"), float("-inf"), True,
               False, "", "5", "50", "abc", "nan", None, [], {}, [1],
               2**53 + 1, -2**53 - 1, -1000, 1000, 0.1, 99.999, -1.0, -100.0,
               -0.0, 0.000001, 99.999999, -0.5, 1.5, " 5 ", "x", (1,), (),
               float("nan"), float("inf"), float("-inf")]
    cl_vals += [rng.uniform(-50, 150) for _ in range(10)]
    for v in cl_vals:
        add_out("quota._clamp", [v], lambda vv=v: tquota._clamp(vv))


def nan_val():
    return float("nan")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    global rng
    rng = random.Random(args.seed)
    record_d5_leak()
    record_aqua_ctl()
    record_turzx()
    record_quota()
    with open(args.out, "w", encoding="utf-8") as fh:
        for rec in LINES:
            fh.write(json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(LINES)} dong, {len(COUNTS)} ham")
    for fn in sorted(COUNTS):
        print(f"  {fn}: {COUNTS[fn]}")


if __name__ == "__main__":
    main()
