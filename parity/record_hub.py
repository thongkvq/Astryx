#!/usr/bin/env python3
"""Ghi mau hanh vi Python cho parity_hub: sysinfo, hwinfo, hub, fps, history.

Goi thang ham Python goc (sysinfo, hwinfo_vsb, rog_lcd, astryx_api,
turzx_screen, fps_pm) voi moi truong gia: gio co dinh, thu muc gia trong
rust/target/parity-hub, psutil/quota/registry gia.

Cach goi: python3 parity/record_hub.py --seed N --out parity/hub.jsonl
Moi dong: {"fn": "<module>.<ham>", "args": [...], "out": ...} (hoac "err": "TenLoi").
Ham sua tham so tai cho co them "args_after". Bytes ghi {"$b": hex}, so thuc dac
biet ghi {"$f": "nan"|"inf"|"-inf"|"-0.0"}.
"""
from __future__ import annotations

import argparse
import collections
import contextlib
import copy
import ctypes
import json
import math
import os
import random
import struct
import sys
import time
import types

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import astryx_api  # noqa: E402
import fps_pm  # noqa: E402
import hwinfo_vsb  # noqa: E402
import rog_lcd  # noqa: E402
import sysinfo  # noqa: E402
import turzx_screen  # noqa: E402
import aqua_leakshield  # noqa: E402
import aura_mb  # noqa: E402
import water_cfg  # noqa: E402
import fan_mb  # noqa: E402

NAN = float("nan")
INF = float("inf")
NINF = float("-inf")
NZERO = -0.0

CACHE_ROOT = os.path.join(ROOT, "rust", "target", "parity-hub", "cache")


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

    def add(self, fn, args, out=None, err=None, args_after=None):
        obj = {"fn": fn, "args": [enc(a) for a in args]}
        if args_after is not None:
            obj["args_after"] = [enc(a) for a in args_after]
        if err is not None:
            obj["err"] = err
        else:
            obj["out"] = enc(out)
        self.lines.append(obj)


def run(rec, fn, cases, call, mutating=False):
    for raw in cases:
        args = copy.deepcopy(list(raw))
        before = copy.deepcopy(args)
        try:
            out = call(*args)
        except Exception as e:  # noqa: BLE001
            rec.add(fn, before, err=type(e).__name__)
            continue
        if mutating:
            rec.add(fn, before, out=out, args_after=copy.deepcopy(args))
        else:
            rec.add(fn, before, out=out)


def ensure(rng, cases, n, gen):
    while len(cases) < n:
        cases.append(gen(rng))
    return cases


def run_seq(rec, fn, st, steps, call):
    """Ghi chuoi goi noi tiep tren cung mot state (state bi sua tai cho)."""
    for rest in steps:
        rest = list(rest)
        before = copy.deepcopy(st)
        try:
            out = call(st, *rest)
        except Exception as e:  # noqa: BLE001
            rec.add(fn, [before] + rest, err=type(e).__name__)
            break
        rec.add(fn, [before] + rest, out=out,
                args_after=[copy.deepcopy(st)] + copy.deepcopy(rest))


@contextlib.contextmanager
def clock(now):
    old_t, old_m = time.time, time.monotonic
    time.time = lambda: now
    time.monotonic = lambda: now
    try:
        yield
    finally:
        time.time = old_t
        time.monotonic = old_m


@contextlib.contextmanager
def patch(obj, name, value):
    old = getattr(obj, name)
    setattr(obj, name, value)
    try:
        yield
    finally:
        setattr(obj, name, old)


@contextlib.contextmanager
def platform(name):
    old = sys.platform
    sys.platform = name
    try:
        yield
    finally:
        sys.platform = old


@contextlib.contextmanager
def leak_shared(snap):
    class Shared:
        def start(self):
            return self

        def snapshot(self):
            return snap

    old = aqua_leakshield.shared
    aqua_leakshield.shared = lambda *a, **k: Shared()
    try:
        yield
    finally:
        aqua_leakshield.shared = old


@contextlib.contextmanager
def d5_shared(snap):
    class Shared:
        def start(self):
            return self

        def snapshot(self):
            return snap

    old = aqua_leakshield.shared if False else None
    import aqua_d5next

    old = aqua_d5next.shared
    aqua_d5next.shared = lambda *a, **k: Shared()
    try:
        yield
    finally:
        aqua_d5next.shared = old


@contextlib.contextmanager
def both_shared(leak, d5):
    with leak_shared(leak), d5_shared(d5):
        yield


# ============================================================ SYSINFO =======

TEXT_POOL = [
    None, "", " ", "  ", "\u00a0", "AMD Ryzen 7 7800X3D 8-Core Processor",
    "  AMD   Ryzen   9   7950X3D  16-Core Processor  ", "Intel(R) Core(TM) i9-13900K",
    "Intel(R) Xeon(R) W-2295 CPU @ 3.30GHz", "AMD EPYC 9654 96-Core Processor",
    "Ryzen 5 7600", "Intel Core i7", "Intel(R) Pentium(R) Gold", "AMD Athlon 3000G",
    "Core i5-12400", "XEON E5-2680 v4", "ultra 7 155H", "đỏ", "ümlaut", "ROG STRIX X870E",
    "ASUS ROG Crosshair X870E Glacial", "NVIDIA GeForce RTX 5080", "GeForce RTX 4070 Ti SUPER",
    "AMD Radeon RX 7900 XTX", "Intel Arc A770", "Microsoft Basic Display Adapter",
    "Samsung M323R2GA3BB0-CQKOL 16GB DDR5", "8 GB", "16 GB GDDR7", "  | 16 GB | GDDR6 | extra",
    0, 1, -1, 5, 2.5, True, False, [], {}, [1, 2, 3], {"a": 1},
]

NUM_POOL = [
    None, "", " ", "0", "1", "3", "3.9", "-3", "+7", " 42 ", "1_000", "1e3", "1e-3",
    "nan", "inf", "-inf", "abc", "đỏ", 0, 1, -1, 5, 3.9, -3.9, 2.5, True, False,
    NAN, INF, NINF, NZERO, 10 ** 18, -10 ** 18, 1e300, 2 ** 31, 2 ** 63,
    [], [1], {}, {"a": 1}, 0.5, 1.5, 1e-9, 0.1 + 0.2, 8.0, 1024 ** 3,
]


def add_sysinfo(rec, rng):
    S = "sysinfo."

    blank_nows = [1700000000.0 + i for i in range(40)] + [0.0, -0.0, 100.5, 1.9,
                                                          1700000000.9, 1700000001.5,
                                                          1700000002.25, 1700000003.75]
    run(rec, S + "_blank", [[n] for n in blank_nows],
        lambda now: _call_blank(now))
    run(rec, S + "_clean_text", [(v,) for v in TEXT_POOL], lambda v: sysinfo._clean_text(v))
    run(rec, S + "clean_cpu_name", [(v,) for v in TEXT_POOL], lambda v: sysinfo.clean_cpu_name(v))
    run(rec, S + "_as_list", [(v,) for v in
        TEXT_POOL[:30] + [(), (1, 2), (None,), (1,), (1, 2, 3), [None], {"a": 1}, 0.0,
                          (True,), [[1]], ("x", "y"), NAN, NZERO]],
        lambda v: sysinfo._as_list(v))
    run(rec, S + "_first_dict", [(v,) for v in TEXT_POOL], lambda v: sysinfo._first_dict(v))

    ci_cases = []
    d_pool = [
        {}, {"Name": "A", "name": "B", "NAME": "C"}, {"name": "B"}, {"NAME": "C"},
        {"  Name  ": "X"}, {"Manufacturer": "ASUS"}, {"manufacturer": "MSI"},
        {"Product": "X870E"}, {"product": "B650"}, {"Name": None}, {"name": 0},
        {"a": 1, "A": 2}, {"A": 3, "a": 4}, None, 5, "abc", [], [1], True,
    ]
    name_sets = [
        ("Name",), ("name",), ("Name", "name"), ("name", "Name"), ("NAME", "Name", "name"),
        ("Manufacturer",), ("Manufacturer", "manufacturer"), ("Product", "product"),
        ("Missing", "Name"), ("Missing",), (), ("A",), ("a",), ("A", "a"),
    ]
    for i in range(48):
        ci_cases.append([d_pool[i % len(d_pool)], *name_sets[i % len(name_sets)]])
    run(rec, S + "_ci_get", ci_cases, lambda d, *names: sysinfo._ci_get(d, *names))

    run(rec, S + "_to_int", [(v,) for v in NUM_POOL], lambda v: sysinfo._to_int(v))
    run(rec, S + "_to_float", [(v,) for v in NUM_POOL], lambda v: sysinfo._to_float(v))
    run(rec, S + "_fmt_num", [(v,) for v in NUM_POOL], lambda v: sysinfo._fmt_num(v))

    gb_pool = NUM_POOL + [1024 ** 2, 1024 ** 3, 2 * 1024 ** 3, 1.5 * 1024 ** 3,
                          17 * 1024 ** 3, 16 * 1024 ** 3, 10 ** 12, -1, 0, 0.25, 1e18]
    run(rec, S + "_gb_from_bytes", [(v,) for v in gb_pool], lambda v: sysinfo._gb_from_bytes(v))

    mon_pool = [
        None, "", "Monitor", ["M", "o", "n"], [77, 111, 110, 0, 65], (77, 111, 110),
        [0, 65], [65, 0, 66], [], [65, 66, "x", 67], [65, None, 66], [65, 999999999, 66],
        [65, -1, 66], [65, 0x10FFFF, 66], [65, 0x110000, 66], [0x41, 0x1E00, 0], 65, 0,
        -1, 2.5, "A\u00a0B", ["768", "0"], ["66.0", "0"], True, False, {}, {"a": 1}, [True, 65],
        [False, 65], ["0", "65"], [0x2103, 0], [0x00B0, 0x43, 0], "  đỏ  ", "\u0000ABC",
        [10**18], [float("nan")], [1.5], "A\x00B", ["x"], [65, 32, 66], [67], [68, 0], [69],
    ]
    run(rec, S + "_decode_monitor_name", [(v,) for v in mon_pool],
        lambda v: sysinfo._decode_monitor_name(v))

    inst_pool = [
        None, "", "  ", "DISPLAY\\X", '"DISPLAY\\X"', "\\\\?\\DISPLAY\\X", "\\\\?\\DISPLAY#X#{abc}",
        "DISPLAY#A#B", "DISPLAY#A#B#C", "#", "##", "\\A\\", "a#b", "A#B#{x}", "  \\\\?\\A#B  ",
        "đỏ", 5, 0, True, False, [], {}, ["a"], "ACPI#ABC#0",
    ]
    run(rec, S + "_norm_inst", [(v,) for v in inst_pool] * 2,
        lambda v: sysinfo._norm_inst(v))

    res_pool = [
        (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160), (5120, 2160),
        (1280, 720), (1024, 768), (1920, 1200), (0, 0), (None, 1080), ("1920", "1080"),
        (1920.0, 1080.0), (1920, "1080"), (True, True), (1920, None), (NAN, INF),
        (7680, 4320), (3440, 1600), (-1, -1),
    ]
    res_pool = res_pool + [
        (1600, 900), (1280, 1024), (1366, 768), (3840, 1600), (2560, 1600),
        (2560, 1080), (5120, 1440), (7680, 2160), (1920, 1080.0), (1920.5, 1080),
        ("2560", 1440), (2560, "1440"), (True, 1080), (False, 1440), ([1920], 1080),
        ({"w": 1920}, 1080), (1920, [1080]), ("", ""), ("QHD", "QHD"), (1e9, 1e9),
        (-1920, -1080),
    ]
    run(rec, S + "label_resolution", [(w, h) for w, h in res_pool] * 1,
        lambda w, h: sysinfo.label_resolution(w, h))

    # ---- _parse_cim / parse_cim ----
    def cim_data(i):
        d = {}
        if i % 5 != 0:
            d["cpu"] = {
                "Name": TEXT_POOL[(i * 3) % 18],
                "NumberOfCores": NUM_POOL[(i * 5) % len(NUM_POOL)],
                "NumberOfLogicalProcessors": NUM_POOL[(i * 7 + 1) % len(NUM_POOL)],
            }
        if i % 7 != 0:
            d["board"] = {"Manufacturer": ["ASUS", None, "đỏ", 5][i % 4],
                          "Product": ["ROG Crosshair X870E Glacial", None, "X870E", 0][i % 4]}
        if i % 3 != 0:
            d["ram"] = [
                {"Manufacturer": ["Samsung", None, "đỏ", 5][i % 4],
                 "PartNumber": ["M323R2GA3BB0", None, " ", 0][(i + 1) % 4],
                 "Capacity": [16 * 1024**3, 8 * 1024**3, None, 0, "34359738368", -1][(i + 2) % 6],
                 "Speed": [4800, 6000, None, "5600", -1][(i + 3) % 5],
                 "ConfiguredClockSpeed": [4800, 6000, None, 0, "5600"][(i + 4) % 5],
                 "SMBIOSMemoryType": [34, 26, 24, 20, 21, 35, None, "34"][(i + 5) % 8]},
                {"Manufacturer": ["Corsair", None][(i + 1) % 2],
                 "PartNumber": "CMK32GX5M2",
                 "Capacity": [16 * 1024**3, None, 0][(i + 2) % 3],
                 "Speed": [5600, None, 0][(i + 3) % 3],
                 "ConfiguredClockSpeed": [None, 0][(i + 4) % 2],
                 "SMBIOSMemoryType": 26},
                i % 4, None, "x",
            ] if i % 6 != 0 else {"Manufacturer": "Kingston", "Capacity": 8 * 1024**3}
        if i % 4 != 0:
            d["gpu"] = [
                {"Name": ["ASUS ROG Astral RTX 5080", "Microsoft Basic Display Adapter",
                          "Intel UHD Graphics 770", None, "đỏ", 5][i % 6],
                 "AdapterRAM": [16 * 1024**3, 2 * 1024**3, None, 0, "4294967296"][(i + 1) % 5]},
                {"Name": ["RTX 5080", "RTX 5090"][i % 2],
                 "AdapterRAM": [32 * 1024**3, None][(i + 2) % 2]},
                i % 5, None,
            ] if i % 8 != 0 else []
        if i % 2 == 0:
            d["monitors"] = mon_pool[(i * 3) % len(mon_pool)]
        if i % 3 == 0:
            d["monitor_params"] = [
                {"InstanceName": inst_pool[i % len(inst_pool)],
                 "MaxHorizontalImageSize": [53.0, 60.0, 0, None, "abc"][i % 5],
                 "MaxVerticalImageSize": [30.0, 34.0, 0, None, "abc"][(i + 1) % 5]},
            ]
        if i % 9 == 0:
            d["ts"] = NUM_POOL[i % len(NUM_POOL)]
        return d

    parse_cases = []
    for i in range(56):
        if i % 8 == 0:
            data = json.dumps(cim_data(i), ensure_ascii=False)
        elif i % 8 == 1:
            data = ("\ufeff" + json.dumps(cim_data(i))).encode("utf-8")
        elif i % 8 == 2:
            data = "{not json"
        elif i % 8 == 3:
            data = json.dumps(cim_data(i)).encode("utf-8")
        elif i % 8 == 4:
            data = ["not", "dict"]
        elif i % 8 == 5:
            data = None
        elif i % 8 == 6:
            data = 5
        else:
            data = cim_data(i)
        parse_cases.append([data, 1700000000 + (i % 5) * 100])
        parse_cases[-1][1] = None  # marker: now comes from case index below
    # rewrite with now explicitly
    clean_parse = []
    for i, (data, _) in enumerate(parse_cases):
        clean_parse.append([data, 1700000000.0 + (i % 7) * 10.0])
    run(rec, S + "_parse_cim", clean_parse,
        lambda data, now: _call_parse_cim(data, now))
    run(rec, S + "parse_cim", clean_parse,
        lambda data, now: _call_parse_cim_public(data, now))

    # _select_gpu
    gpu_cases = []
    for i in range(44):
        data = cim_data(i) if i % 5 else None
        if i % 6 == 0 and isinstance(data, dict):
            data = dict(data)
            data.pop("gpu", None)
        regs = [
            [],
            [{"name": "ASUS ROG Astral RTX 5080", "bytes": 16 * 1024**3}],
            [{"name": "Small", "bytes": 4 * 1024**3}, {"name": "Big", "bytes": 24 * 1024**3}],
            [{"name": "NoBytes", "bytes": None}],
            [{"name": "Zero", "bytes": 0}],
            [{"name": "OnlyReg", "bytes": None}, {"name": "Second", "bytes": 0}],
            [{"name": None, "bytes": 16 * 1024**3}],
            [{"name": "  spaced  ", "bytes": 8 * 1024**3}],
            [{"name": 5, "bytes": 8 * 1024**3}],
            [{"bytes": 8 * 1024**3}],
            None, 5, "abc", ["x"],
        ][i % 14]
        gpu_cases.append([data, regs])
    run(rec, S + "_select_gpu", gpu_cases,
        lambda data, regs: _call_select_gpu(data, regs))

    # _monitor_records
    mon_rec_cases = []
    for i in range(44):
        mons = [
            None, [], [{"InstanceName": "D1", "UserFriendlyName": [65, 66, 0]}],
            [{"InstanceName": "D1", "UserFriendlyName": "Mon One"},
             {"InstanceName": "D2", "UserFriendlyName": "Mon Two"}],
            [{"InstanceName": "\\\\?\\D1#X#{a}", "UserFriendlyName": [77, 111, 110]}],
            [{"InstanceName": None, "UserFriendlyName": "NoInst"}],
            [{"InstanceName": "D1"}, {"InstanceName": "D1", "UserFriendlyName": "Later"}],
            [5, None, "x", {"InstanceName": "D1", "UserFriendlyName": "Ok"}],
            [{"instancename": "D1", "userfriendlyname": "lower"}],
        ][i % 9]
        params = [
            None, [],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": 53, "MaxVerticalImageSize": 30}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": 60, "MaxVerticalImageSize": 34},
             {"InstanceName": "D2", "MaxHorizontalImageSize": 52, "MaxVerticalImageSize": 33}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": 0, "MaxVerticalImageSize": 30}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": None, "MaxVerticalImageSize": 30}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": "abc", "MaxVerticalImageSize": 30}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": 1, "MaxVerticalImageSize": 1}],
            [{"InstanceName": "D1", "MaxHorizontalImageSize": 53, "MaxVerticalImageSize": 30},
             {"InstanceName": "D1", "MaxHorizontalImageSize": 60, "MaxVerticalImageSize": 34}],
        ][(i + 1) % 9]
        mon_rec_cases.append([mons, params])
    ensure(rng, mon_rec_cases, 46, lambda r: [
        [{"InstanceName": r.choice(["D1", "D2", None, " D1 ", "\\D1#x"]),
          "UserFriendlyName": r.choice([[65, 66, 0], "ABC", None, [0], [65, None, 66], 65])}],
        [{"InstanceName": r.choice(["D1", "D2", None, " D1 "]),
          "MaxHorizontalImageSize": r.choice([53, 60, 0, None, "abc", 53.3]),
          "MaxVerticalImageSize": r.choice([30, 34, 0, None, "abc", 30.1])}],
    ])
    run(rec, S + "_monitor_records", mon_rec_cases,
        lambda mons, params: sysinfo._monitor_records(mons, params))

    # _detect_displays(monitors, params, raw, fb)
    dd_cases = []
    raw_pool = [
        None, [], [{"name": "Mon", "w": 1920, "h": 1080, "hz": 60, "primary": True,
                    "device_path": "DISPLAY#D1"}],
        [{"name": None, "w": None, "h": None, "hz": None, "primary": False,
          "device_path": "\\\\?\\DISPLAY#D1#X"}],
        [{"name": "A", "w": 2560, "h": 1440, "hz": 144, "primary": False,
          "device_path": "D2"}, {"name": "B", "w": 1920, "h": 1080, "hz": 60,
                                  "primary": True, "device_path": "D1"}],
        [{"name": "NoPath", "w": 1920, "h": 1080, "hz": 60, "primary": False}],
        [{"name": "Bad", "w": 0, "h": 0, "hz": 0, "primary": 0, "device_path": ""}],
        [{"name": "Link", "w": 1920, "h": 1080, "hz": 60, "primary": True,
          "device_path": "DISPLAY#D1#ABC"}],
        [{"name": "Sub", "w": 1920, "h": 1080, "hz": 60, "primary": True,
          "device_path": "X"}],
        "abc", 5, [{"name": "Extra", "w": 3840, "h": 2160, "hz": 120, "primary": False,
                    "device_path": None}],
    ]
    fb_pool = [None, [], [{"name": "FB", "w": 1920, "h": 1080, "hz": 60, "inch": 24,
                            "primary": True}],
               [{"name": None, "w": None, "h": None, "hz": None, "inch": None, "primary": True}],
               "abc"]
    mons_pool = mon_rec_cases
    for i in range(50):
        mons, params = mons_pool[(i * 3) % len(mons_pool)]
        dd_cases.append([mons, params, raw_pool[i % len(raw_pool)], fb_pool[i % len(fb_pool)]])
    ensure(rng, dd_cases, 56, lambda r: [
        r.choice(mons_pool[:6])[0], r.choice(mons_pool[:6])[1], r.choice(raw_pool), r.choice(fb_pool)])
    run(rec, S + "_detect_displays", dd_cases,
        lambda mons, params, raw, fb: _call_detect_displays(mons, params, raw, fb))

    # detect
    det_cases = []
    for i in range(48):
        data = cim_data(i)
        regs = gpu_cases[i % len(gpu_cases)][1]
        raw = raw_pool[i % len(raw_pool)]
        fb = fb_pool[i % len(fb_pool)]
        if i % 9 == 0:
            data = None
        if isinstance(data, dict) and i % 3:
            data = dict(data)
            data["copyright"] = 2026
        det_cases.append([data, regs, raw, fb, 1700000000.0 + (i % 4)])
    run(rec, S + "detect", det_cases,
        lambda data, regs, raw, fb, now: _call_detect(data, regs, raw, fb, now))

    # _prefer_manual
    pm_cases = []
    for i in range(48):
        man = TEXT_POOL[(i * 3) % len(TEXT_POOL)]
        det = TEXT_POOL[(i * 7 + 1) % len(TEXT_POOL)]
        pm_cases.append(["CPU", man, det])
    run(rec, S + "_prefer_manual", pm_cases,
        lambda key, man, det: sysinfo._prefer_manual(key, man, det))
    nums_man = ["7800X3D", "Ryzen 7 7800X3D", "5800X", "ROG STRIX X870E", "X870E GLACIAL",
                "RTX 5080", "5080", "ASUS ROG Astral RTX 5080", "5090", "", " ", None, 5,
                "8GB", "16 GB DDR5", "đỏ", "i9-13900K", "13900K", "intel", "AMD"]
    nums_det = ["AMD Ryzen 7 7800X3D 8-Core Processor", "Intel(R) Core(TM) i9-13900K",
                "ASUS ROG Crosshair X870E Glacial", "ASUS ROG Astral RTX 5080 16GB",
                "Some Board With 123 456", "No digits here", "đỏ 16 GB", "", None, 5]
    pm2 = [["CPU", nums_man[i % len(nums_man)], nums_det[i % len(nums_det)]]
           for i in range(44)]
    run(rec, S + "_prefer_manual", pm2,
        lambda key, man, det: sysinfo._prefer_manual(key, man, det))

    run(rec, S + "_title_case_hw", [(v,) for v in TEXT_POOL], lambda v: sysinfo._title_case_hw(v))
    run(rec, S + "_cpu_display_name", [(v,) for v in TEXT_POOL], lambda v: sysinfo._cpu_display_name(v))

    cpu_det_cases = []
    cpu_vals = [None, 0, 1, 8, 16, 32, True, False, "8", 8.5, [], {}, -1, 10 ** 18]
    for i in range(44):
        c = cpu_vals[i % len(cpu_vals)]
        t = cpu_vals[(i * 3 + 1) % len(cpu_vals)]
        cpu_det_cases.append([{"cores": c, "threads": t} if i % 4 else None])
    run(rec, S + "_cpu_detail", cpu_det_cases, lambda cpu: sysinfo._cpu_detail(cpu))
    det_pool = [None, "", " ", "1T", "8C / 16T", "a | b | ", "|", "  |  ", "a|b||c",
                "đỏ | 2", 5, True, [], [1, "a"], {"a": 1}, "|||", " x "]
    run(rec, S + "_detail_segments", [(v,) for v in det_pool] * 3,
        lambda v: sysinfo._detail_segments(v))

    gpu_det_cases = []
    vd_pool = [None, "", "16 GB", "16 GB GDDR7", "x | 16 GB | GDDR6 | extra",
               "GDDR7 | 16 GB", "8GB", " 16GB ", "16 GB GDDR6X", "16 gb gddr7", "|",
               "  | 8 GB |  | GDDR6 | ", "đỏ | 8 GB GDDR7", 5, True, "16 GB  GDDR7"]
    vram_pool = [None, 0, 0.0, 8, 16, 16.0, 12.5, 1.5, 0.5, 1024, "16", True, False,
                 NAN, INF, [16], {}, "abc"]
    for i in range(48):
        gpu_det_cases.append([vd_pool[i % len(vd_pool)], vram_pool[i % len(vram_pool)]])
    run(rec, S + "_gpu_detail", gpu_det_cases,
        lambda manual_detail, vram_gb: sysinfo._gpu_detail(manual_detail, vram_gb))

    mem_cases = []
    for i in range(48):
        ram = {
            "total_gb": [None, 32, 32.0, 0, -1, "32", True, False, 1.5, NAN][i % 10],
            "modules": [
                {"maker": ["Samsung", None, "", "đỏ", 5][i % 5],
                 "part": ["M323R2GA3BB0", None, " "][i % 3],
                 "gb": [16, 16.0, None, 8, 0, "16", True, 16.5][(i * 3) % 8]},
                {"maker": [None, "Corsair"][i % 2],
                 "part": "CMK32GX5M2",
                 "gb": [16, None, 16.0, 32][(i * 5) % 4]},
            ] if i % 6 else [],
            "type": ["DDR5", "DDR4", None, "", "ddr5", 5][i % 6],
            "speed_mts": [6000, 4800, None, 0, "5600", True, 6000.0][(i * 7) % 7],
        }
        if i % 7 == 0:
            ram.pop("total_gb", None)
        if i % 8 == 0:
            ram["modules"] = None
        mem_cases.append([ram])
    ensure(rng, mem_cases, 56, lambda r: [{
        "total_gb": r.choice([None, 32, 32.0, 16.5, "32"]),
        "modules": r.choice([[], None,
            [{"maker": r.choice(["Samsung", None, ""]), "part": r.choice(["ABC", None]),
              "gb": r.choice([16, 16.0, None, 8])}
             for _ in range(r.choice([1, 2, 3]))]]),
        "type": r.choice(["DDR5", "DDR4", None]),
        "speed_mts": r.choice([6000, 4800, None, 6000.0]),
    }])
    run(rec, S + "_memory_value", mem_cases, lambda ram: sysinfo._memory_value(ram))
    run(rec, S + "_memory_detail", mem_cases, lambda ram: sysinfo._memory_detail(ram))

    disp_pool = [
        None, [], [{"primary": True, "name": "A"}], [{"primary": False, "name": "B"},
                                                       {"primary": True, "name": "A"}],
        [{"name": "A"}, {"name": "B", "primary": 0}], [{"name": "A", "primary": 1}],
        [5, "x", None, {"name": "A"}], "abc", 5, {}, [{}], [{"primary": False}],
        [{"primary": True}, {"primary": True, "name": "Second"}],
    ]
    disp_pool = disp_pool + [
        [{"primary": True, "name": "A", "extra": 1}, {"primary": True, "name": "B"}],
        [{"primary": False}, {"name": "C"}, {"primary": True, "name": "D"}],
        [{"name": "NoPrimary"}, {"name": "NoPrimary2"}],
        [{"primary": 1, "name": "One"}], [{"primary": 0, "name": "Zero"}],
        [{"primary": "yes", "name": "Str"}], [{"primary": "", "name": "Empty"}],
        [{"primary": [], "name": "List"}], [{"primary": [1], "name": "List1"}],
        [{"primary": None, "name": "Null"}], [{"name": "N1"}, {"name": "N2"}],
        [{"primary": False, "name": "F1"}, {"primary": False, "name": "F2"}],
        [{"primary": True, "name": "T1"}, {"primary": False, "name": "F1"}],
        [{"name": "X", "primary": 2}], [{"name": "Y", "primary": -1}],
        [{"name": "Z", "primary": {"a": 1}}], [{"name": "W", "primary": "0"}],
        [{"name": "V", "primary": " "}], [{"name": "U", "primary": 0.0}],
        [{"name": "T", "primary": 0.5}], [{"name": "S", "primary": True, "w": 1}],
        [{"name": "R", "primary": False, "w": 1}], [{"name": "Q", "primary": None}],
        [{"name": "P", "primary": []}], [{"name": "O", "primary": {}}],
        [{"name": "N", "primary": (1, 2)}], [{"name": "M", "primary": [0]}],
    ]
    run(rec, S + "_pick_display", [(d,) for d in (disp_pool * 2)[:64]],
        lambda d: sysinfo._pick_display(d))

    disp_rec = [
        {}, {"inch": None}, {"inch": 0}, {"inch": 24}, {"inch": 24.0}, {"inch": 27.5},
        {"inch": 24, "w": 1920, "h": 1080}, {"w": 1920, "h": 1080},
        {"w": 2560, "h": 1440, "hz": 144}, {"w": 0, "h": 0, "hz": 0},
        {"w": None, "h": 1080, "hz": 60}, {"w": 3440, "h": 1440, "hz": 100},
        {"name": "Mon", "w": 3840, "h": 2160, "hz": 60}, {"name": None}, {"name": ""},
        {"name": "M", "w": 0, "h": 1080}, {"name": 5, "w": 1920, "h": 1080},
        {"inch": "24"}, {"w": "1920", "h": "1080"}, {"hz": "60"},
        {"w": 1920, "h": 1080, "hz": 59.94}, {"w": 1920, "h": 1080, "hz": 60.0},
        {"inch": True, "w": 1024, "h": 768}, None, 5, "abc",
    ]
    run(rec, S + "_display_value", [(d,) for d in (disp_rec * 2)[:48]],
        lambda d: sysinfo._display_value(d))
    run(rec, S + "_display_detail", [(d,) for d in (disp_rec * 2)[:48]],
        lambda d: sysinfo._display_detail(d))

    gpu_names = [
        "ASUS ROG Astral RTX 5080 OC", "NVIDIA GeForce RTX 4070 Ti SUPER", "RTX5090",
        "GeForce GTX 1080", "AMD Radeon RX 7900 XTX", "RX7900XTX", "Intel Arc A770",
        "ARC 380", "RTX 5090 Super", "RTX 5090 Ti", "RTX 5090 Ti SUPER", "rtx 4090 ti",
        "GIGABYTE RTX 3060 8GB", "GeForce RTX 2060", "Radeon RX 580", "NVIDIA L40S",
        "Some GPU 12345", "GPU", "GPU 4080", "RTX 408", "RTX 40800", "RTX 4080Ti",
        "GTX 1660 SUPER", "RTX 5090 XT", "ARC A770 16GB", "  RTX  5080  ",
        "Đồ họa RTX 5080", "RTX-5080", "RTX_5080", "XRTX 5080", "RTX 5080X",
        "RTX 5080 Ti X", "Ti", "GTX 980", "GTX 980 Ti", "RTX 2080 SUPER", "RX 6800 XT",
        "RX 6800 XTX", "R9 390", "ARC B580", None, "", 5, "abc", "NoDigits",
        "GPU 0000", "RTX0001", "GTX 100", "RTX 12345",
    ]
    run(rec, S + "_extract_gpu_model", [(v,) for v in gpu_names] * 2,
        lambda v: sysinfo._extract_gpu_model(v))

    # build_rig
    keys_pool = ["CPU", "MAINBOARD", "GPU", "MEMORY", "DISPLAY", "cpu", "other", 5, None,
                 "Fan", "STORAGE", ""]
    for i in range(56):
        manual_items = []
        for j in range((i % 3) + 1):
            k = keys_pool[(i + j * 4) % len(keys_pool)]
            man_vals = [None, "", "  Ryzen 7 7800X3D ", "ROG STRIX X870E", "RTX 5080",
                        "ASUS ROG Astral RTX 5080", 5, True]
            manual_items.append([k, man_vals[(i + j) % len(man_vals)],
                                 [None, "", "extra | detail", "16 GB GDDR6", "|"][(i + j) % 5]])
        if i % 5 == 0:
            manual_items.append("not-a-list")
        if i % 7 == 0:
            manual_items.append(["CPU"])
        manual = {
            "title": ["My Rig", None, "", 5][i % 4],
            "subtitle": ["Sub", None][i % 2],
            "items": manual_items,
            "badges": [["cpu", "ram", "gpu", "fourth"], [], ["x"], 5, "abc"][i % 5],
            "extra": 1,
        }
        info = cim_data(i)
        if i % 11 == 0:
            manual = None
        if i % 13 == 0:
            info = None
        if i % 5 == 2 and isinstance(info, dict):
            info = dict(info)
            info["displays"] = [{"name": "Mon", "w": 1920, "h": 1080, "hz": 60,
                                 "inch": 24, "primary": True}]
        br_cases_i = [manual, info]
        if i == 0:
            br_cases = []
        globals().setdefault("_br_tmp", {})[i] = br_cases_i
    _br_tmp = globals().pop("_br_tmp")
    br_cases = [_br_tmp[i] for i in range(56)]
    run(rec, S + "build_rig", br_cases, lambda manual, info: sysinfo.build_rig(manual, info))

    # _rig_summary
    rs_cases = []
    for i in range(48):
        info = cim_data(i)
        if not isinstance(info, dict):
            info = {}
        if i % 6 == 0:
            info = dict(info)
            info["cpu"] = {"name": ["Ryzen 9", None, "", 5][i % 4]}
            info["ram"] = {"total_gb": [32, None, "32", 0][i % 4],
                           "type": ["DDR5", None, ""][i % 3],
                           "speed_mts": [6000, None, 0][i % 3]}
            info["gpu"] = {"name": ["RTX 5080", None, "", 5][i % 4],
                           "vram_gb": [16, None, 0, "16"][i % 4]}
            info["displays"] = disp_pool[i % len(disp_pool)]
        if i % 7 == 0:
            info = None
        rs_cases.append([info])
    ensure(rng, rs_cases, 56, lambda r: [r.choice([
        None, {}, {"cpu": {"name": r.choice(["Ryzen 9", None, 5])},
                   "ram": {"total_gb": r.choice([32, None, "32"]),
                           "type": r.choice(["DDR5", None]), "speed_mts": r.choice([6000, None])},
                   "gpu": {"name": r.choice(["RTX 5080", None, 5]),
                           "vram_gb": r.choice([16, None, "16"])},
                   "displays": r.choice(disp_pool)}, 5, "abc", []])])
    run(rec, S + "_rig_summary", rs_cases, lambda info: astryx_api._rig_summary(info))

    # _sysinfo_cache_load / _sysinfo_cache_save
    os.makedirs(CACHE_ROOT, exist_ok=True)
    cache_load_cases = []
    cache_contents = [
        None, "", "not json", "[]", "{}", '{"cpu": null}', "null", "5", '"abc"',
        '{"cpu": {"name": "Ryzen"}, "ts": 1}', '{"board": {}}', '{"ram": null}',
        '{"gpu": {"name": "RTX 5080"}}', '{"displays": []}', '{"ts": 0}',
        '{"other": 1}', '{"cpu": 5, "other": 1}', '{"cpu": {}, "board": {}, "ram": {}}',
        '\ufeff{"cpu": {}}', '{"cpu": {"cores": 8}, "extra": [1, 2]}',
        '{"displays": [{"name": "Mon", "primary": true}]}',
        '{"ram": {"modules": [{"maker": "Samsung", "gb": 16}]}}',
        '{"a": 1}\n', '  {"ts": 2}  ', '{bad', '{"cpu": }', "true", "1e3",
    ]
    for i in range(44):
        rel = "rust/target/parity-hub/cache/load_%02d.json" % i
        real = os.path.join(ROOT, rel)
        content = cache_contents[i % len(cache_contents)]
        if content is None:
            try:
                os.remove(real)
            except OSError:
                pass
        else:
            os.makedirs(os.path.dirname(real), exist_ok=True)
            with open(real, "w", encoding="utf-8", newline="\n") as f:
                f.write(content)
        cache_load_cases.append([rel])
    run(rec, S + "_sysinfo_cache_load", cache_load_cases,
        lambda rel: _call_cache_load(rel))

    cache_save_cases = []
    for i in range(44):
        info = [
            None, 5, "abc", [], {}, {"cpu": {"name": "Ryzen 7", "cores": 8, "threads": 16}},
            {"board": {"maker": "ASUS", "product": "X870E"}},
            {"ram": {"total_gb": 32, "type": "DDR5", "speed_mts": 6000, "modules": []}},
            {"gpu": {"name": "RTX 5080", "vram_gb": 16}},
            {"displays": [{"name": "Mon", "w": 1920, "h": 1080, "hz": 60,
                           "inch": 24, "primary": True}], "ts": 1700000000},
            {"ts": 1.5, "cpu": {"name": "đỏ"}, "extra": {"k": [1, 2, 3]}},
            {"cpu": None, "board": None, "ram": None, "gpu": None, "displays": None},
            {"a": True, "b": False, "c": None, "d": NAN, "e": INF, "f": -0.0},
            {"name": "đỏ", "list": [None, True, 1.5, "x"]},
        ][i % 14]
        rel = "rust/target/parity-hub/cache/save_%02d.json" % i
        real = os.path.join(ROOT, rel)
        try:
            os.remove(real)
        except OSError:
            pass
        cache_save_cases.append([rel, info])
    # unwritable / missing dir cases
    for i in range(4):
        rel = "rust/target/parity-hub/cache/missing_dir_%d/x.json" % i
        real = os.path.join(ROOT, rel)
        try:
            os.remove(real)
        except OSError:
            pass
        cache_save_cases.append([rel, {"cpu": {"name": "x"}}])
    run(rec, S + "_sysinfo_cache_save", cache_save_cases,
        lambda rel, info: _call_cache_save(rel, info))


def _call_blank(now):
    with clock(now):
        return sysinfo._blank()


def _call_parse_cim(data, now):
    with clock(now):
        return sysinfo._parse_cim(data)


def _call_parse_cim_public(data, now):
    with clock(now):
        return sysinfo.parse_cim(data)


def _call_select_gpu(data, regs):
    with patch(sysinfo, "_read_registry_gpus", lambda: regs):
        return sysinfo._select_gpu(data)


def _call_detect_displays(mons, params, raw, fb):
    with patch(sysinfo, "_query_display_config", lambda: raw), \
            patch(sysinfo, "_fallback_display", lambda recs: fb):
        return sysinfo._detect_displays(mons, params)


def _call_detect(data, regs, raw, fb, now):
    with clock(now), platform("win32"), \
            patch(sysinfo, "_query_cim", lambda: data), \
            patch(sysinfo, "_read_registry_gpus", lambda: regs), \
            patch(sysinfo, "_query_display_config", lambda: raw), \
            patch(sysinfo, "_fallback_display", lambda recs: fb):
        return sysinfo.detect()


def _call_cache_load(rel):
    real = os.path.join(ROOT, rel)
    with patch(astryx_api, "_sysinfo_cache_path", lambda: real):
        return astryx_api._load_sysinfo_cache()


def _call_cache_save(rel, info):
    real = os.path.join(ROOT, rel)
    with patch(astryx_api, "_sysinfo_cache_path", lambda: real):
        ok = astryx_api._save_sysinfo_cache(info)
    text = None
    try:
        with open(real, "r", encoding="utf-8") as f:
            text = f.read()
    except OSError:
        pass
    return [ok, text]


# ============================================================ HWINFO ========

_HDR = struct.Struct("<IIIqIIIIII")
_SN = struct.Struct("<II128s128s")
_RD = struct.Struct("<III128s128s16sdddd")


def _pad(b, n):
    if isinstance(b, str):
        b = b.encode("latin-1", "replace")
    return b.ljust(n, b"\0")[:n]


def _make_shared(sig=0x53695748, sensors=None, records=None, s_off=None, s_size=None,
                 r_off=None, r_size=None, s_num=None, r_num=None, s_names=None,
                 raw_r=None):
    sensors = sensors if sensors is not None else [b"CPU"]
    records = records if records is not None else [(0, b"Temp", b"\xb0C", 50.0)]
    s_off = _HDR.size if s_off is None else s_off
    s_size = _SN.size if s_size is None else s_size
    r_off = (s_off + s_size * len(sensors)) if r_off is None else r_off
    r_size = _RD.size if r_size is None else r_size
    s_num = len(sensors) if s_num is None else s_num
    r_num = len(records) if r_num is None else r_num
    hdr = _HDR.pack(sig, 0, 0, 0, s_off, s_size, s_num, r_off, r_size, r_num)
    body = bytearray()
    for i, sensor in enumerate(sensors):
        body += _SN.pack(i, i, _pad("S%d" % i, 128), _pad(sensor, 128))
    for i, rec in enumerate(records):
        if raw_r is not None and i == 0:
            body += raw_r.ljust(_RD.size, b"\0")[:_RD.size]
            continue
        sidx, label, unit, val = rec
        body += _RD.pack(i, sidx, i, b"", _pad(label, 128), _pad(unit, 16),
                         float(val), 0.0, 0.0, 0.0)
    out = hdr + bytes(body)
    target = max(r_off + r_size * r_num, s_off + s_size * s_num, len(out))
    if target > len(out):
        out += b"\0" * (target - len(out))
    return out


def _call_hwinfo_decode(buf):
    hw = rog_lcd.HwinfoSensors.__new__(rog_lcd.HwinfoSensors)
    big = ctypes.create_string_buffer(2 * 1024 * 1024)
    if buf:
        ctypes.memmove(big, buf, min(len(buf), 2 * 1024 * 1024))
    addr = ctypes.addressof(big)

    class K:
        def OpenFileMappingW(self, *a):
            return 1

        def MapViewOfFile(self, *a):
            return addr

        def UnmapViewOfFile(self, *a):
            return 1

        def CloseHandle(self, *a):
            return 1

    hw.k = K()
    hw.ok = False
    with platform("win32"):
        out = hw.read()
    return [out, hw.ok]


def _call_hwinfo_registry(key_path, values):
    class FakeKey:
        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    class FakeReg:
        HKEY_CURRENT_USER = object()

        def OpenKey(self, root, path):
            if values is None:
                raise OSError("no key")
            return FakeKey()

        def QueryValueEx(self, key, name):
            if values is not None and name in values:
                return (values[name], 1)
            raise OSError("no value")

    return hwinfo_vsb.read_registry(key_path, registry=FakeReg())


def add_hwinfo(rec, rng):
    H = "hwinfo."
    lf_text = [
        None, "", " ", "0", "1", "-1", "+1", "1.5", "-1.5", "1,5", "1.234", "1,234",
        "1.234,56", "1,234.56", "1.234.567", "1,234,567", "251,762,738", "251.762.738",
        " 1 234,5 ", "\u00a01\u00a0234,5\u00a0", "1_000", "abc", "1e3", "nan", "inf",
        "-inf", "1,2,3", "1.2.3", "12,34", ".5", ",5", "5.", "5,", "+", "-", "1,2345",
        "1.2345", "1234", "0,5", "00", "-0", "1.5.6,7", "1,5.6", 0, 1, 1.5, -2.5,
        True, False, NAN, INF, [], "đỏ",
    ]
    lf_units = ["", "rpm", "MHz", "khz", "Hz", "KB", "MB", "GB", "TB", "B", "byte",
                "bytes", " RPM ", "°C", "%", "W", "Mhz", "mhz", None, 5, "rpm ", "RPM"]
    lf_cases = []
    for i in range(64):
        lf_cases.append([lf_text[i % len(lf_text)], lf_units[i % len(lf_units)]])
    ensure(rng, lf_cases, 72, lambda r: [
        r.choice([r.choice(lf_text), "%d.%03d" % (r.randint(0, 999), r.randint(0, 999)),
                  "%d,%03d" % (r.randint(0, 999), r.randint(0, 999))]),
        r.choice(lf_units)])
    run(rec, H + "_locale_float", lf_cases,
        lambda text, unit: hwinfo_vsb._locale_float(text, unit))

    pv_text = [
        None, "", " ", "31 °C", "31°C", "31,5 °C", "31.5 °C", "1.234,56 °C", "1,234.56 MHz",
        "251,762,738 MB", "Không", "N/A", "abc", "12 RPM", "1.5 W", "3,4 %", "-5 °C",
        "+5 °C", " 12.5  V ", "1_000 RPM", "nan", "inf", "1,2,3", "12,345", "12.345",
        "0", "-0", "1e3", "\u00a031 °C", "°C", "%", "  ", "5", "5.0", "5,0", "5.000",
        0, 1, 1.5, True, False, [], "đỏ", "31\u00a0°C", "31\t°C",
    ]
    run(rec, H + "parse_value", [(v,) for v in pv_text] * 2,
        lambda text: hwinfo_vsb.parse_value(text))

    row_pool = [
        {}, {"value": "31 °C"}, {"value_raw": "31.5"}, {"value": "31 °C", "value_raw": "32"},
        {"value": "31 °C", "value_raw": ""}, {"value": "31 °C", "value_raw": None},
        {"value": None}, {"value": None, "value_raw": None},
        {"value": 5}, {"value": 5.5}, {"value": True}, {"value": [1, "x"]},
        {"value": {"a": 1}}, {"value": "Không", "value_raw": "1,5"},
        {"value": "0", "value_raw": 0}, {"value_raw": "1,234"}, {"value_raw": "abc"},
        {"value": "1.234,5 °C", "value_raw": "1.234,5"}, {"sensor": "CPU"},
        {"value": "31 °C", "value_raw": "  "}, {"value": "31 °C", "value_raw": [1]},
        {"value": "31 °C", "value_raw": {"a": 1}}, {"value": "nan °C"},
        {"value": "inf °C"}, {"value": "12,345 kPa"}, {"value": "12.345 kPa"},
        {"value": "1,2,3 °C"}, {"value": " 1 234,5 RPM "}, {"value": "251,762,738 MB"},
        None, 5, "abc", [],
    ]
    run(rec, H + "_row_value", [(r,) for r in row_pool] * 2,
        lambda row: hwinfo_vsb._row_value(row))

    rows_cases = []
    for i in range(48):
        rows = [
            [],
            [{"sensor": "CPU", "label": "Temp", "value": "31 °C"}],
            [{"sensor": "CPU", "label": "Temp", "value": "31 °C"},
             {"sensor": "CPU", "label": "Temp", "value": "40 °C"}],
            [{"sensor": " CPU ", "label": " Temp ", "value": "31 °C"}],
            [{"sensor": "", "label": "Temp", "value": "31 °C"},
             {"sensor": "CPU", "label": "", "value": "31 °C"}],
            [{"sensor": None, "label": "L", "value": "1"},
             {"sensor": "S", "label": None, "value": "1"}],
            [{"sensor": "S", "label": "L", "value": "Không"}],
            [{"sensor": "S", "label": "L", "value": "1", "value_raw": "2"}],
            [{"sensor": 5, "label": 6, "value": 7}],
            [{"sensor": True, "label": False, "value": "1"}],
            [5, None, "x", {"sensor": "S", "label": "L", "value": "1"}],
            [{"sensor": "S", "label": "L", "value": "1.234,5 °C"}],
            [{"sensor": "S", "label": "L", "value": "nan", "value_raw": "3"}],
            [{"sensor": "S", "label": "L", "value": "3", "value_raw": "nan"}],
            [{"sensor": "S1", "label": "L1", "value": "1"},
             {"sensor": "S2", "label": "L2", "value": "2"}],
            None, 5, "abc", [],
            [{"sensor": "S", "label": "L", "value": "1", "extra": 1}],
            [{"sensor": "đỏ", "label": "°C", "value": "-0.0 °C"}],
        ][i % 20]
        if i % 7 == 0:
            rows = rows
        rows_cases.append([rows])
    ensure(rng, rows_cases, 56, lambda r: [[
        {"sensor": r.choice(["CPU", "GPU", "", None, 5]),
         "label": r.choice(["Temp", "Clock", "", None]),
         "value": r.choice(["31 °C", "Không", "1.234,5", None, 5, "x"]),
         "value_raw": r.choice([None, "", "32", "1,5", "abc", 7])}
        for _ in range(r.choice([0, 1, 2]))]])
    run(rec, H + "rows_to_dict", rows_cases,
        lambda rows: hwinfo_vsb.rows_to_dict(rows))

    # decode_shared
    shared_cases = []
    for i in range(48):
        sig = [0x53695748, 0x44414544, 0, 12345][i % 4]
        sensors = [
            [b"CPU"], [b"CPU", b"GPU"], [], [b"CPU\0extra"], [b"CPU\xff\x00"],
            [b"", b"RAM"], [b"A" * 30], [b"\xb0C"], [b"CPU", b"CPU"],
            [b"CPU 1", b"CPU 2", b"CPU 3"],
        ][i % 10]
        records = [
            [],
            [(0, b"Temp", b"\xb0C", 50.0)],
            [(0, b"Temp", b"\xb0C", 50.0), (0, b"Load", b"%", 12.5)],
            [(0, b"Temp", b"\xb0C", 50.0), (0, b"Temp", b"\xb0C", 60.0)],
            [(5, b"Temp", b"\xb0C", 50.0)],
            [(1, b"Temp", b"\xb0C", 50.0), (0, b"Load", b"%", 12.5)],
            [(0, b"Temp\0x", b"unit\0x", -0.0)],
            [(0, b"\xb0C", b"\xb0C", float("nan"))],
            [(0, b"inf", b"W", float("inf"))],
            [(0, b"ninf", b"W", float("-inf"))],
            [(0, b"", b"", 0.0)],
            [(0, b"Long" * 40, b"Unit" * 20, 1.5)],
            [(0, b"Temp", b"\xb0C", 50.0), (1, b"Temp2", b"W", 7.0)],
        ][i % 13]
        shared_cases.append([_make_shared(sig=sig, sensors=sensors, records=records)])
    # bad header sizes / offsets but safe counts
    shared_cases.extend([
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[], s_size=0)],
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[(0, b"L", b"U", 1.0)], r_size=0)],
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[], s_num=0, r_num=0)],
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[], s_off=0)],
        [b""],
        [b"\0" * 10],
        [b"\0" * 40],
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[], s_num=20, s_size=0)],
        [_make_shared(sig=0x53695748, sensors=[b"CPU"], records=[], r_num=5, r_size=0)],
    ])
    ensure(rng, shared_cases, 64, lambda r: [
        _make_shared(sig=r.choice([0x53695748, 0x44414544, 0]),
                     sensors=[r.choice([b"CPU", b"GPU", b"RAM", b"\xff\xfe"])]
                     + ([b"Second"] if r.random() < 0.5 else []),
                     records=[(r.randint(0, 2), r.choice([b"Temp", b"Load", b"\xb0C"]),
                               r.choice([b"\xb0C", b"%", b"RPM"]),
                               r.choice([50.0, -0.0, 1.5, float("nan"), float("inf")]))
                              for _ in range(r.choice([0, 1, 2, 3]))])])
    run(rec, H + "decode_shared", shared_cases, _call_hwinfo_decode)

    # read_registry(values)
    reg_cases = []
    base_vals = {
        "Sensor0": "CPU", "Label0": "Temp", "Value0": "31 °C", "ValueRaw0": "31.5",
        "Sensor1": "GPU", "Label1": "Load", "Value1": "12 %",
        "Sensor3": "RAM", "Label3": "Used", "Value3": 5, "ValueRaw3": "5.5",
    }
    reg_cases.append([hwinfo_vsb.VSB_KEY, base_vals])
    reg_cases.append([hwinfo_vsb.VSB_KEY, None])
    reg_cases.append(["Software\\Other", {}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor0": None, "Label0": "L"}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor0": 42, "Label0": 5, "Value0": [1, 2], "ValueRaw0": {"a": 1}}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor0": True, "Label0": None, "Value0": None, "ValueRaw0": None}])
    # gap 64
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor63": "S63", "Label63": "L63", "Value63": "1"}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor62": "S62", "Label62": "L62", "Value62": "1"}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor0": "A", "Sensor1": "B", "Sensor2": "C"}])
    reg_cases.append([hwinfo_vsb.VSB_KEY, {"Sensor0": "A", "Value0": "x", "Label0": None,
                                           "ValueRaw0": None, "Sensor128": "late"}])
    for i in range(44):
        vals = {}
        for j in range(0, 5):
            if (i + j) % 3 == 0:
                vals["Sensor%d" % j] = ["S%d" % j, 5, None, True][(i + j) % 4]
                vals["Label%d" % j] = ["L%d" % j, None, 7][(i + j) % 3]
                vals["Value%d" % j] = ["1 °C", None, 5, "abc"][(i + j) % 4]
                if (i + j) % 2:
                    vals["ValueRaw%d" % j] = ["1,5", None, "", 8][(i + j) % 4]
        reg_cases.append([hwinfo_vsb.VSB_KEY, vals])
    ensure(rng, reg_cases, 56, lambda r: [hwinfo_vsb.VSB_KEY, {
        "Sensor%d" % r.randint(0, 4): r.choice(["CPU", "GPU", None, 5]),
        "Label%d" % r.randint(0, 4): r.choice(["Temp", None, 6]),
        "Value%d" % r.randint(0, 4): r.choice(["31 °C", None, 5, "x"]),
    }])
    run(rec, H + "read_registry", reg_cases,
        lambda key_path, values: _call_hwinfo_registry(key_path, values))


# ============================================================ FPS ===========

def _mon_from_state(mon_state):
    logs = mon_state.setdefault("logs", [])
    mon = fps_pm.FpsMonitor(lambda msg: logs.append(msg))
    mon.frames = collections.defaultdict(lambda: collections.deque(maxlen=2000))
    for entry in mon_state.get("frames") or []:
        pid, sc, items = entry
        dq = collections.deque(maxlen=2000)
        for item in items:
            a, t, ms = item
            dq.append((a, t, ms))
        mon.frames[(pid, sc)] = dq
    mon.apps = {}
    for entry in mon_state.get("apps") or []:
        pid, app = entry
        mon.apps[pid] = app
    ls = mon_state.get("last_state")
    mon._last_state = tuple(ls) if ls is not None else None
    mon.error = mon_state.get("error")
    mon.proc = None
    mon.exe = None
    return mon


def _state_from_mon(mon, st):
    st["frames"] = [[pid, sc, [[a, t, ms] for a, t, ms in dq]]
                    for (pid, sc), dq in mon.frames.items()]
    st["apps"] = [[pid, app] for pid, app in mon.apps.items()]
    st["last_state"] = list(mon._last_state) if mon._last_state is not None else None
    st["error"] = mon.error
    return st


def _call_reader(st, lines, now):
    logs = st.setdefault("logs", [])
    mon = _mon_from_state(st)

    class Proc:
        def __init__(self, ls):
            self.stdout = iter(ls)

        def poll(self):
            return 0

    proc = Proc(list(lines))
    mon.proc = proc
    with clock(now):
        mon._reader(proc)
    _state_from_mon(mon, st)
    return st


def _call_fps(st, pid, full, now, need_fullscreen):
    mon = _mon_from_state(st)
    with clock(now), patch(fps_pm, "_foreground", lambda: (pid, bool(full))):
        out = mon.fps(need_fullscreen)
    _state_from_mon(mon, st)
    return out


def add_fps(rec, rng):
    F = "fps."
    header = "Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n"
    lines_pool = [
        [],
        [header],
        [header, "game.exe,1234,0x1,16.6,0.1\n"],
        [header, "game.exe,1234,0x1,NA,0.1\n"],
        [header, "game.exe,1234,0x1,0.05,0.1\n", "game.exe,1234,0x1,1000,0.2\n",
         "game.exe,1234,0x1,0.06,0.3\n"],
        ["Application,ProcessID,SwapChainAddress,MsBetweenPresents,TimeInSeconds\n",
         "game.exe,1234,0x1,16.6,0.1\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,1234,0x1,16.6\n"],
        ["Header,ProcessID,FrameTime,CPUStartTime\n", "x,1,10,1\n"],
        ["Application,FrameTime,CPUStartTime\n", "game.exe,10,1\n",
         "game.exe,11,2\n"],
        ["Application,ProcessID,FrameTime\n", "game.exe,abc,10\n", "game.exe,1,NA\n"],
        ["Application,ProcessID,FrameTime,CPUStartTime\n", "\n", "  \n",
         "game.exe,1,10,abc\n", "game.exe,1,10,1\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,1,0x1,10,1\n", "other.exe,2,0x2,20,1\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,1,0x1,10,1\n",
         "Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,1,0x1,20,2\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime,Extra\n",
         "game.exe,1,0x1,10,1,zzz\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game,with,comma,1,0x1,10,1\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,1,0x1,-5,1\n", "game.exe,1,0x1,0,1\n"],
        ["Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n",
         "game.exe,-1,0x1,10,1\n", "game.exe,0,0x1,11,1\n"],
        ["Application,ProcessID,FrameTime\n", "game.exe,1,10\n",
         "game.exe,1,11\n", "game.exe,1,12\n"],
    ]
    cases = []
    for i in range(48):
        st = {
            "frames": [
                [1, "0x1", [[1000.0, 1.0, 10.0], [1001.0, 2.0, 20.0]]],
                [2, "0x2", [[900.0, 0.5, 30.0]]],
            ] if i % 2 else [],
            "apps": [[1, "game.exe"], [2, "other.exe"]] if i % 3 else [],
            "last_state": [1, False, False, True] if i % 4 == 0 else None,
            "error": "old error" if i % 5 == 0 else None,
            "logs": ["old log"] if i % 6 == 0 else [],
        }
        cases.append([st, lines_pool[i % len(lines_pool)], 1000.0 + (i % 5) * 0.5])
    ensure(rng, cases, 56, lambda r: [
        {"frames": [[r.randint(0, 5), r.choice(["0x1", "0x2", ""]),
                     [[r.uniform(990, 1004), r.choice([0.1, 1.0, None]),
                       r.uniform(5, 40)] for _ in range(r.randint(0, 4))]]
                    for _ in range(r.randint(0, 2))],
         "apps": [[r.randint(0, 5), r.choice(["game.exe", "other.exe", ""])]],
         "last_state": r.choice([None, [1, True, True, True], [1, False, False, False]]),
         "error": r.choice([None, "x"]), "logs": []},
        [header, "game.exe,%d,0x1,%.2f,%.1f\n" % (r.randint(0, 3), r.uniform(0, 50),
                                                  r.uniform(0, 5))],
        r.uniform(995, 1010)])
    run(rec, F + "_reader", cases, _call_reader, mutating=True)

    frame_sets = [
        [],
        [[1, "0x1", [[1000.0, 1.0, 10.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1001.0, 2.0, 20.0], [1001.5, 2.5, 30.0]]]],
        [[1, "0x1", [[1000.0, None, 10.0], [1000.5, None, 20.0]]]],
        [[1, "0x1", [[990.0, 1.0, 10.0], [991.0, 2.0, 20.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0]]], [1, "0x2", [[1000.0, 1.0, 20.0],
                                                            [1000.5, 1.5, 30.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0]]], [2, "0x2", [[1000.0, 1.0, 20.0],
                                                            [1000.5, 1.5, 30.0]]]],
        [[1, "0x1", []]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.4, 20.0], [1000.9, 1.9, 30.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1002.0, 3.0, 20.0], [1002.5, 3.5, 30.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0], [1005.0, 6.0, 30.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.2, 1.2, 10.0], [1000.4, 1.4, 10.0],
                     [1000.6, 1.6, 10.0]]]],
        [[1, "0x1", [[1000.0, None, 10.0], [1000.5, None, 20.0], [1003.0, None, 30.0]]]],
        [[1, "0x1", [[999.5, 1.0, 10.0], [1000.0, 1.5, 20.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]],
         [3, "0x3", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]]],
        [[1, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]],
         [1, "0x2", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0],
                     [1000.6, 1.6, 20.0]]]],
        [["1", "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]]],
        [[1, None, [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]]],
        [[None, "0x1", [[1000.0, 1.0, 10.0], [1000.5, 1.5, 20.0]]]],
    ]
    fps_cases = []
    for i in range(56):
        st = {
            "frames": copy.deepcopy(frame_sets[i % len(frame_sets)]),
            "apps": [[1, "game.exe"], [2, "other.exe"]] if i % 3 else [],
            "last_state": [1, False, False, True] if i % 4 == 0 else None,
            "error": None,
            "logs": [],
        }
        pid = [1, 2, None, 3, 0, "1", True][i % 7]
        full = [True, False, 1, 0, None, "x", [], [1]][i % 8]
        now = [1000.0, 1000.5, 1001.0, 1004.0, 1006.5, 999.0, 1010.0][i % 7]
        need = [True, False, 0, 1, None, "x"][i % 6]
        fps_cases.append([st, pid, full, now, need])
    ensure(rng, fps_cases, 64, lambda r: [
        {"frames": [[r.randint(0, 3), "0x1",
                     [[r.uniform(995, 1005), r.choice([None, r.uniform(0, 5)]),
                       r.uniform(5, 40)] for _ in range(r.randint(0, 5))]]
                    for _ in range(r.randint(0, 3))],
         "apps": [[1, "game.exe"]], "last_state": None, "error": None, "logs": []},
        r.choice([1, 2, 0]),
        r.choice([True, False]),
        r.choice([1000.0, 1001.0, 1005.0]),
        r.choice([True, False])])
    run(rec, F + "fps", fps_cases, _call_fps, mutating=True)

    # chuoi doc noi tiep: co khung -> mat khung (qua han) -> co lai
    st = {
        "frames": [[1, "0x1", [[1700000000.0, 1.0, 10.0], [1700000000.5, 1.5, 20.0]]]],
        "apps": [[1, "game.exe"]], "last_state": None, "error": None, "logs": [],
    }
    run_seq(rec, F + "fps", st, [
        (1, True, 1700000001.0, True),
        (1, True, 1700000004.0, True),
        (1, False, 1700000005.0, True),
        (1, False, 1700000006.6, False),
        (2, True, 1700000007.0, True),
    ], _call_fps)
    st["frames"] = [[1, "0x1", [[1700000010.0, 10.0, 16.0], [1700000010.2, 10.2, 17.0]]]]
    run_seq(rec, F + "fps", st, [
        (1, True, 1700000011.0, True),
        (1, False, 1700000012.0, False),
        (1, True, 1700000014.5, True),
    ], _call_fps)

    st_r = {"frames": [], "apps": [], "last_state": None, "error": None, "logs": []}
    hdr = "Application,ProcessID,SwapChainAddress,FrameTime,CPUStartTime\n"
    hdr2 = "Application,ProcessID,SwapChainAddress,MsBetweenPresents,TimeInSeconds\n"
    run_seq(rec, F + "_reader", st_r, [
        ([hdr, "game.exe,1,0x1,10.0,0.1\n", "game.exe,1,0x1,11.0,0.2\n"], 1700000000.0),
        (["game.exe,1,0x1,NA,0.3\n", "game.exe,1,0x1,12.0,0.4\n"], 1700000001.0),
        ([hdr2, "game.exe,1,0x1,13.0,0.5\n", "other.exe,2,0x2,20.0,0.6\n"], 1700000002.0),
        (["Application,FrameTime\n", "game.exe,10.0\n"], 1700000003.0),
        ([hdr, "game.exe,1,0x1,0.05,0.7\n", "game.exe,1,0x1,1000,0.8\n",
          "game.exe,1,0x1,14.0,0.9\n"], 1700000004.0),
    ], _call_reader)


# ============================================================ HISTORY =======

def _hist_from_state(st):
    H = turzx_screen.History.__new__(turzx_screen.History)
    H.maxlen = st["maxlen"]
    H._data = {}
    for key, vals in st.get("data") or []:
        H._data[key] = collections.deque(vals, maxlen=H.maxlen)
    H._lock = __import__("threading").Lock()
    return H


def _hist_state(H):
    return {"maxlen": H.maxlen,
            "data": [[k, list(v)] for k, v in H._data.items()]}


def add_history(rec, rng):
    P = "history."
    init_cases = []
    sec_pool = [600, 600.0, 60, 60.0, 1, 0, -1, -0.5, 0.5, 1.5, 2.5, 10, 10.0,
                "600", "60.5", "abc", "", None, True, False, NAN, INF, NINF,
                NZERO, 1e18, [], {}, [60]]
    rate_pool = [1.0, 1, 0.5, 2, 2.5, 10, 0, -1, "1", "abc", "", None, True, False,
                 NAN, INF, NINF, NZERO, 1e18, [], {}]
    for i in range(48):
        init_cases.append([sec_pool[i % len(sec_pool)], rate_pool[i % len(rate_pool)]])
    # default constructor too
    init_cases.append([])
    ensure(rng, init_cases, 56, lambda r: [
        r.choice([r.randint(-10, 700), r.uniform(-10, 700), "60", NAN, None, True]),
        r.choice([r.uniform(-2, 5), 1.0, 0, "1", NAN, None])])
    run(rec, P + "History.__init__", init_cases,
        lambda *a: _hist_state(turzx_screen.History(*a)))

    def mk_state(maxlen=600, data=None):
        return {"maxlen": maxlen, "data": data or []}

    val_pool = [None, "", " ", "1", "1.5", " 2 ", "nan", "inf", "-inf", "abc", "đỏ",
                0, 1, -1, 2.5, 100.0, True, False, NAN, INF, NINF, NZERO, 1e300, 2 ** 63,
                [], [1], {}, {"value": 5}, {"value": "5", "unit": "x"},
                [5, "x"], ["5", "°C"], (5,), (5, "°C")]
    append_cases = []
    for i in range(56):
        st = mk_state(maxlen=[1, 2, 3, 5, 10, 600][i % 6],
                      data=[["a", [1.0, 2.0]]] if i % 2 else [])
        append_cases.append([st, ["a", "b", "c", "đỏ", 5, ""][i % 6],
                             copy.deepcopy(val_pool[i % len(val_pool)])])
    ensure(rng, append_cases, 64, lambda r: [
        mk_state(maxlen=r.choice([1, 2, 3, 5]), data=[["x", [r.uniform(-5, 5)]]]),
        r.choice(["a", "b", "x", "cpu_temp", "đỏ", ""]),
        r.choice([r.uniform(-10, 100), r.randint(-5, 100), "12.5", None, NAN, True,
                  [3, "x"]])])
    run(rec, P + "History.append", append_cases, _call_history("append"),
        mutating=True)

    ext_cases = []
    data_pool = [
        {"a": 1, "b": 2}, {"a": "3", "b": None}, {"a": [1, "x"]}, {}, None, 5,
        "abc", [], [1, 2], {"value": 5},
    ]
    keys_pool = [None, ["a"], ["b", "a"], ["a", "c"], "ab", [], ["a", "a"],
                 5, "abc", {"a": 1}, ["a", 5], [None]]
    for i in range(56):
        st = mk_state(maxlen=[1, 2, 3, 5][i % 4], data=[["a", [1.0]]] if i % 3 else [])
        ext_cases.append([st, copy.deepcopy(data_pool[i % len(data_pool)]),
                          copy.deepcopy(keys_pool[i % len(keys_pool)])])
    ensure(rng, ext_cases, 64, lambda r: [
        mk_state(maxlen=r.choice([1, 2, 3]), data=[]),
        {"a": r.choice([1, "2", None]), "b": r.choice([r.uniform(-2, 5), None])},
        r.choice([None, ["a"], ["b"], ["a", "b"], "ab", []])])
    run(rec, P + "History.extend", ext_cases, _call_history("extend"),
        mutating=True)

    val_cases = []
    for i in range(44):
        st = mk_state(maxlen=3, data=[["a", [1.0, 2.0]], ["b", [3.0]]] if i % 2 else [])
        val_cases.append([st, ["a", "b", "c", "missing", 5, None][i % 6]])
    ensure(rng, val_cases, 52, lambda r: [
        mk_state(maxlen=2, data=[[r.choice(["a", "b"]), [1.0]]]),
        r.choice(["a", "b", "x"])])
    run(rec, P + "History.values", val_cases,
        lambda st, key: _call_history_values(st, key))

    snap_cases = []
    snap_keys_pool = [None, [], ["a"], ["b", "a"], ["a", "c"], "ab", 5, {"a": 1},
                      ["a", 5], [None], ""]
    for i in range(48):
        st = mk_state(maxlen=3, data=[["a", [1.0, 2.0]], ["b", [3.0]], ["c", []]]
                      if i % 2 else [])
        snap_cases.append([st, copy.deepcopy(snap_keys_pool[i % len(snap_keys_pool)])])
    ensure(rng, snap_cases, 56, lambda r: [
        mk_state(maxlen=2, data=[[r.choice(["a", "b", "c"]), [1.0, 2.0]]]),
        r.choice([None, ["a"], ["b", "a"], [], "ab"])])
    run(rec, P + "History.snapshot", snap_cases, _call_history_snapshot)

    clear_cases = []
    for i in range(44):
        st = mk_state(maxlen=3, data=[["a", [1.0]], ["b", [2.0]]] if i % 2 else [])
        clear_cases.append([st])
    run(rec, P + "History.clear", clear_cases, _call_history_clear, mutating=True)

    st = {"maxlen": 3, "data": []}
    run_seq(rec, P + "History.append", st, [
        ("a", 1.0), ("a", 2.0), ("a", 3.0), ("a", 4.0), ("b", 5.0),
        ("b", "6.5"), ("b", None), ("c", "7,5"),
    ], _call_history("append"))
    run_seq(rec, P + "History.extend", st, [
        ({"a": 10.0, "b": "11"}, ["a", "b"]),
        ({"a": 12.0}, None),
        ({"d": 13.0, "a": "14"}, ["d"]),
    ], _call_history("extend"))
    run_seq(rec, P + "History.values", st, [("a",), ("b",), ("d",), ("missing",)],
            _call_history_values)
    run_seq(rec, P + "History.snapshot", st, [(None,), (["a", "b"],), (["d", "x"],),
                                              ([],)], _call_history_snapshot)
    run_seq(rec, P + "History.clear", st, [(), ()], _call_history_clear)


def _call_history(method):
    def call(st, *rest):
        H = _hist_from_state(st)
        getattr(H, method)(*rest)
        new = _hist_state(H)
        st.clear()
        st.update(new)
        return None
    return call


def _call_history_values(st, key):
    return _hist_from_state(st).values(key)


def _call_history_snapshot(st, keys):
    return _hist_from_state(st).snapshot(keys)


def _call_history_clear(st):
    H = _hist_from_state(st)
    H.clear()
    new = _hist_state(H)
    st.clear()
    st.update(new)
    return None


# ============================================================ HUB ===========

VCPU = rog_lcd.VIRTUAL_CPU
VRAM = rog_lcd.VIRTUAL_RAM
VFPS = rog_lcd.VIRTUAL_FPS
VVATER = rog_lcd.VIRTUAL_WATER


def _call_sensor_hub_read(inp):
    class Obj:
        def __init__(self, data=None):
            self.data = data

        def read(self):
            return self.data

    hub = rog_lcd.SensorHub.__new__(rog_lcd.SensorHub)
    hub.source = "auto"
    hub.log = lambda *a: None
    hub.basic = Obj(inp.get("basic")) if inp.get("basic") is not None else None
    hub.hw = Obj(inp.get("hw")) if inp.get("hw") is not None else None
    hub.lhm = Obj(inp.get("lhm")) if inp.get("lhm") is not None else None
    wsrc = inp.get("water_source")
    hub.water_source = lambda: wsrc
    hub._virtual = rog_lcd.SensorHub._virtual

    import sensor_lhm

    lv = inp.get("lhm_virtual")
    with patch(rog_lcd.hwinfo_vsb, "read", lambda: inp.get("reg")), \
            patch(sensor_lhm, "virtual", lambda vals: {} if lv is None else lv), \
            patch(fps_pm, "current_fps", lambda: inp.get("fps")), \
            both_shared(inp.get("leak"), inp.get("d5")):
        return rog_lcd.SensorHub.read(hub)


def _call_basic_read(inp):
    ps = inp.get("ps")
    nv = inp.get("nv")

    class Ps:
        def cpu_percent(self, _):
            return ps.get("cpu_percent")

        def cpu_freq(self):
            f = ps.get("cpu_freq")
            return None if f is None else types.SimpleNamespace(**f)

        def virtual_memory(self):
            v = ps.get("vm")
            return None if v is None else types.SimpleNamespace(**v)

    class Nv:
        def nvmlDeviceGetTemperature(self, g, x):
            return nv.get("temp")

        def nvmlDeviceGetUtilizationRates(self, g):
            return types.SimpleNamespace(gpu=nv.get("load"))

        def nvmlDeviceGetPowerUsage(self, g):
            return nv.get("power")

        def nvmlDeviceGetClockInfo(self, g, x):
            return nv.get("clock")

        def nvmlDeviceGetMemoryInfo(self, g):
            return types.SimpleNamespace(used=nv.get("vram_used"))

    bs = rog_lcd.BasicSensors.__new__(rog_lcd.BasicSensors)
    bs.ps = Ps() if ps is not None else None
    bs.nv = Nv() if nv is not None else None
    bs.gpu = object()
    return bs.read()


def _call_absorb_clock(st, data, now):
    fake = types.SimpleNamespace(_cpu_clock=st.get("cpu_clock"),
                                 _cpu_clock_ts=st.get("cpu_clock_ts"))
    with clock(now):
        astryx_api.AstryxController._absorb_clock(fake, data)
    st["cpu_clock"] = getattr(fake, "_cpu_clock", None)
    st["cpu_clock_ts"] = getattr(fake, "_cpu_clock_ts", None)
    return None


def _call_absorb_power(st, data, now):
    fake = types.SimpleNamespace(_cpu_power=st.get("cpu_power"),
                                 _cpu_power_ts=st.get("cpu_power_ts"))
    with clock(now):
        astryx_api.AstryxController._absorb_power(fake, data)
    st["cpu_power"] = getattr(fake, "_cpu_power", None)
    st["cpu_power_ts"] = getattr(fake, "_cpu_power_ts", None)
    return None


def _call_led_water_temp(st, now):
    fake = types.SimpleNamespace(
        _water_lock=__import__("threading").RLock(),
        _water_hist=collections.deque(st.get("water_hist") or []),
    )
    with clock(now):
        return astryx_api.AstryxController._led_water_temp(fake)


def _bind(fake, *names):
    for name in names:
        setattr(fake, name, types.MethodType(getattr(astryx_api.AstryxController, name), fake))


def _call_read_led_temp(st, source, now):
    class Hub:
        def read(self):
            return copy.deepcopy(st.get("hub_data"))

    c = types.SimpleNamespace()
    c._lock = __import__("threading").RLock()
    c.applied = st.get("applied")
    c._water_lock = __import__("threading").RLock()
    c._water_hist = collections.deque(st.get("water_hist") or [])
    c._gpu_sample = st.get("gpu_sample")
    c._cpu_temp = st.get("cpu_temp")
    c._ram_temp = st.get("ram_temp")
    c._temp_ts = st.get("temp_ts")
    c._get_hub = lambda: Hub()
    _bind(c, "_led_water_temp", "_read_led_temp", "_read_cpu_temp", "_read_sensor_float",
          "_set_temps", "_temps_fresh")
    with clock(now), both_shared(st.get("leak_snap"), st.get("d5_snap")):
        out = c._read_led_temp(source)
    st["applied"] = c.applied
    st["water_hist"] = list(c._water_hist)
    st["cpu_temp"] = c._cpu_temp
    st["ram_temp"] = c._ram_temp
    st["temp_ts"] = c._temp_ts
    return out


def _call_read_fan_temps(st, now):
    class Hub:
        def read(self):
            return copy.deepcopy(st.get("hub_data"))

    class Reader:
        def __init__(self, data):
            self.storage_ts = data.get("storage_ts")
            self.storage = data.get("storage")

        def storage_snapshot(self, with_hist=False):
            return {"drives": []}

    c = types.SimpleNamespace()
    c._lock = __import__("threading").RLock()
    c.applied = st.get("applied")
    c._water_lock = __import__("threading").RLock()
    c._water_hist = collections.deque(st.get("water_hist") or [])
    c._water_alarm = st.get("water_alarm")
    c._gpu_sample = st.get("gpu_sample")
    c._cpu_temp = st.get("cpu_temp")
    c._ram_temp = st.get("ram_temp")
    c._temp_ts = st.get("temp_ts")
    c._get_hub = lambda: Hub()
    ssd = st.get("ssd")
    c._ssd_reader = (lambda: None) if ssd is None else (lambda: Reader(ssd))
    c._log = lambda msg: st.setdefault("logs", []).append(msg)
    _bind(c, "_read_fan_temps", "_update_water", "_set_temps", "_temps_fresh")
    with clock(now), both_shared(st.get("leak_snap"), st.get("d5_snap")):
        out = c._read_fan_temps()
    st["applied"] = c.applied
    st["water_hist"] = list(c._water_hist)
    st["water_alarm"] = c._water_alarm
    st["cpu_temp"] = c._cpu_temp
    st["ram_temp"] = c._ram_temp
    st["temp_ts"] = c._temp_ts
    return out


def _call_water_tel(st, now):
    c = types.SimpleNamespace(
        _water_lock=__import__("threading").RLock(),
        _water_hist=collections.deque(st.get("water_hist") or []),
        _water_alarm=st.get("water_alarm"),
        _log=lambda msg: None,
    )
    with clock(now), leak_shared(st.get("leak_snap")):
        return astryx_api.AstryxController._water_tel(c)


def _call_update_water(st, hub_data, now):
    class Hub:
        def read(self):
            return copy.deepcopy(st.get("hub_data"))

    c = types.SimpleNamespace()
    c._lock = __import__("threading").RLock()
    c.applied = st.get("applied")
    c._water_lock = __import__("threading").RLock()
    c._water_hist = collections.deque(st.get("water_hist") or [])
    c._water_alarm = st.get("water_alarm")
    c._log = lambda msg: st.setdefault("logs", []).append(msg)
    c._get_hub = lambda: Hub()
    _bind(c, "_update_water")
    with clock(now), both_shared(st.get("leak_snap"), st.get("d5_snap")):
        out = c._update_water(hub_data)
    st["applied"] = c.applied
    st["water_hist"] = list(c._water_hist)
    st["water_alarm"] = c._water_alarm
    return out


def _call_connection_status(st):
    class TR:
        def info(self):
            if st.get("turzx_raise"):
                raise RuntimeError("no turzx")
            return st.get("turzx_info")

    c = types.SimpleNamespace()
    c.applied = st.get("applied")
    c.cfg = st.get("cfg")
    c._fan_snap = st.get("fan_snap")
    c.gpu_feed = types.SimpleNamespace(running=st.get("gpu_feed_running"))
    c._gpu_sample = st.get("gpu_sample")
    c.turzx_runner = TR()
    c.lcd_dev = types.SimpleNamespace(is_open=st.get("lcd_open"))
    c.aura = types.SimpleNamespace(is_open=st.get("aura_open"))
    c.fan_ctrl = types.SimpleNamespace(is_open=st.get("fan_open"))
    _bind(c, "_connection_status")
    out = c._connection_status()
    st["applied"] = c.applied
    return out


def _call_get_telemetry(st, now):
    class TR:
        def info(self):
            return st.get("turzx")

    class Hub:
        def read(self):
            return copy.deepcopy(st.get("hub_data"))

    c = types.SimpleNamespace()
    c._lock = __import__("threading").RLock()
    c.applied = st.get("applied")
    c.cfg = st.get("cfg")
    c._gpu_sample = st.get("gpu_sample")
    c._cpu_temp = st.get("cpu_temp")
    c._ram_temp = st.get("ram_temp")
    c._cpu_clock = st.get("cpu_clock")
    c._cpu_clock_ts = st.get("cpu_clock_ts")
    c._cpu_power = st.get("cpu_power")
    c._cpu_power_ts = st.get("cpu_power_ts")
    c._mb_rows = st.get("mb_rows")
    c._fan_snap = st.get("fan_snap")
    c._fan_temps = st.get("fan_temps")
    c._fan_targets = st.get("fan_targets")
    c.live_runner = types.SimpleNamespace(running=st.get("live_running"))
    c.gpu_feed = types.SimpleNamespace(running=st.get("gpu_feed_running"))
    c._vga_lcd_on = st.get("vga_lcd_on")
    c.mb_temp = types.SimpleNamespace(running=st.get("mb_temp_led_running"))
    c.gpu_temp_led = types.SimpleNamespace(running=st.get("vga_temp_led_running"))
    c._mb_temp_sample = st.get("mb_temp_sample")
    c._vga_temp_sample = st.get("vga_temp_sample")
    c._upload_progress = st.get("upload_progress")
    c.turzx_runner = TR()
    c.updater = types.SimpleNamespace(telemetry=lambda: st.get("update"))
    c.lcd_dev = types.SimpleNamespace(is_open=st.get("lcd_open"))
    c.aura = types.SimpleNamespace(is_open=st.get("aura_open"))
    c.fan_ctrl = types.SimpleNamespace(is_open=st.get("fan_open"))
    c._water_lock = __import__("threading").RLock()
    c._water_hist = collections.deque(st.get("water_hist") or [])
    c._water_alarm = st.get("water_alarm")
    c._log = lambda msg: st.setdefault("logs", []).append(msg)
    c._ssd_tel = lambda: st.get("ssd_tel")
    c._ram_tel = lambda: st.get("ram_tel")
    c._aqua_tel = lambda: st.get("aqua_tel")
    c._get_hub = lambda: Hub()
    _bind(c, "_water_tel", "_update_water", "_connection_status")
    with clock(now), patch(astryx_api, "get_system_theme", lambda: st.get("sys_theme")), \
            both_shared(st.get("leak_snap"), st.get("d5_snap")):
        out = astryx_api.AstryxController.get_telemetry(c)
    st["applied"] = c.applied
    st["water_hist"] = list(c._water_hist)
    st["water_alarm"] = c._water_alarm
    return out


def _call_find_hub(hub, labels, sensor_pats, prefixes, starts):
    return turzx_screen._find_hub(hub, labels, sensor_pats=sensor_pats,
                                  prefixes=prefixes, starts=starts)


def _call_datafeed_build(st, raw, now):
    class Hub:
        def read(self):
            return copy.deepcopy(raw.get("hub"))

    class Reader:
        def __init__(self, drives):
            self.drives = drives

        def storage_snapshot(self, with_hist=False):
            return {"drives": self.drives}

    class Ctl:
        def __init__(self):
            self.applied = st.get("applied")
            self.cfg = raw.get("cfg")
            self._fan_snap = raw.get("fan_snap")
            self._gpu_sample = raw.get("gpu_sample")
            self._cpu_temp = raw.get("cpu_temp")
            self._cpu_clock = raw.get("cpu_clock")

        def _get_hub(self):
            return Hub()

        def _ssd_reader(self):
            drives = raw.get("ssd_drives")
            if drives == "__ERR__":
                raise RuntimeError("ssd")
            if drives is None:
                return None
            return Reader(drives)

    sentinel = object()
    old_ps = sys.modules.get("psutil", sentinel)

    def _mk(kind, keys):
        val = raw.get(kind)
        if val is None:
            return None
        return types.SimpleNamespace(**{k: val.get(k) for k in keys if k in val})

    if raw.get("has_psutil", True):
        m = types.ModuleType("psutil")
        m.net_io_counters = lambda: _mk("net", ("bytes_recv", "bytes_sent"))
        m.disk_io_counters = lambda: _mk("disk", ("read_bytes", "write_bytes"))
        m.virtual_memory = lambda: _mk("vm", ("total", "available", "percent"))
        sys.modules["psutil"] = m
    else:
        sys.modules["psutil"] = None

    def _prev(entry):
        if entry is None:
            return None
        t, data = entry
        if data is None:
            return (t, None)
        return (t, types.SimpleNamespace(**data))

    def _dump_prev(entry):
        if entry is None:
            return None
        t, obj = entry
        if obj is None:
            return [t, None]
        d = {}
        for k in ("bytes_recv", "bytes_sent", "read_bytes", "write_bytes"):
            if hasattr(obj, k):
                d[k] = getattr(obj, k)
        return [t, d]

    try:
        ctrl = Ctl()
        df = turzx_screen.DataFeed(ctrl)
        df._prev_net = _prev(st.get("prev_net"))
        df._prev_disk = _prev(st.get("prev_disk"))
        with clock(now), patch(turzx_screen.quota, "load",
                               lambda override=None: raw.get("quota_block")):
            data, reg = df.build(now)
        st["applied"] = ctrl.applied
        st["prev_net"] = _dump_prev(df._prev_net)
        st["prev_disk"] = _dump_prev(df._prev_disk)
        return [data, reg]
    finally:
        if old_ps is sentinel:
            sys.modules.pop("psutil", None)
        else:
            sys.modules["psutil"] = old_ps


def _filled_applied():
    """cfg day du mac dinh cua aura/fan/gpu (dung chinh ham Python de tao input)."""
    a = {}
    aura_mb.fill_cfg(a)
    fan_mb.fill_cfg(a)
    astryx_api._ensure_gpu_cfg(a)
    return a


def add_hub(rec, rng):
    H = "hub."
    # ---- ascii_fold / panel_value
    vn_pool = [
        None, "", " ", "Nhiệt độ", "ĐỘ ẨM", "đường", "Đường", "49°C", "49 °C",
        "49° C", "49 ° C", "49°Cx", "49°c", "21.5°C 100%", "℃", "49℃", "°C", "° C",
        "Nhiệt độ nước làm mát", "Công suất CPU", "T_sensor", "đ", "Đ", "\u0301",
        "e\u0301", "ümlaut", "Tiếng Việt có dấu", "  đỏ  ", "Nhiệt\tđộ\n", "°",
        "°°C", "  °  C  ", "a°C", "°Ca", "°C ", " °C", "10°C.", "10°C,", "10°C/",
        "Robot", "Ð", "ð", "ư", "Ư", "ơ", "Ơ", "ă", "Ă", "â", "Â", "ê", "Ê", "ô", "Ô",
        5, 0, True, False, [], [1], "abc", "xyz", "°CX",
    ]
    run(rec, H + "ascii_fold", [(v,) for v in vn_pool] * 1,
        lambda text: rog_lcd.ascii_fold(text))
    run(rec, H + "ascii_fold", [(v,) for v in ["", "đ", "Đ", "°", "\u0301", "a\u0301",
                                               None, 5, [], "℃", "Nhiệt độ"]],
        lambda text: rog_lcd.ascii_fold(text))

    pv_cases = []
    lim_pool = [43, 0, 1, 2, 3, 5, 10, 20, 100, -1, -2, -5, True, False, 2.9, "5",
                None, [], 1000]
    for i in range(56):
        pv_cases.append([vn_pool[i % len(vn_pool)], lim_pool[i % len(lim_pool)]])
    ensure(rng, pv_cases, 64, lambda r: [
        r.choice(["49°C", "Nhiệt độ 49°C", "đỏ", "21.5°C 100%", "°C", "℃", "abc",
                  "Tiếng Việt", "  °  C  "]),
        r.choice([43, 0, 1, 2, 3, 5, -1, 10])])
    run(rec, H + "panel_value", pv_cases, lambda text, limit: rog_lcd.panel_value(text, limit))

    # ---- leakshield_keys / d5next_keys
    leak_snaps = [
        None, 5, "abc", [], {},
        {"pressure_mbar": 120.5, "pressure_min": 80.0, "pressure_max": 250.0,
         "pressure_target": 150.0, "temp1": 30.2, "temp2": 31.0, "pump_rpm": 2100,
         "flow_lh": 85.5, "reservoir_ml": 400, "filled_ml": 320},
        {"pressure_mbar": 0}, {"pressure_mbar": None, "temp1": None},
        {"pressure_mbar": "120,5"}, {"pressure_mbar": " 1_000 "},
        {"pressure_mbar": True, "temp1": False}, {"pressure_mbar": NAN, "temp1": INF},
        {"pressure_mbar": -0.0}, {"pressure_mbar": "abc", "temp1": [1]},
        {"pressure_mbar": {"x": 1}, "temp1": "nan"},
        {"pressure_mbar": 10 ** 18}, {"unknown": 5},
        {"pressure_mbar": "1e3", "flow_lh": "1e-3"},
    ]
    leak_cases = [[s] for s in leak_snaps]
    ensure(rng, leak_cases, 48, lambda r: [{k: r.choice([r.uniform(-100, 500),
                                                          r.randint(-10, 1000), "12.5",
                                                          None, NAN, True, "abc"])
                                            for k in r.sample(list(dict(
        pressure_mbar=0, pressure_min=0, pressure_target=0, pressure_max=0, temp1=0,
        temp2=0, pump_rpm=0, flow_lh=0, reservoir_ml=0, filled_ml=0)), r.randint(0, 10))}])
    run(rec, H + "leakshield_keys", leak_cases, lambda snap: rog_lcd.leakshield_keys(snap))

    d5_snaps = [
        None, 5, "abc", [], {},
        {"coolant": 32.5, "pump": {"rpm": 2200, "pct": 45, "watt": 12.5},
         "fan": {"rpm": 800}, "flow_lh": 90.0},
        {"coolant": None, "pump": None, "fan": None, "flow_lh": None},
        {"coolant": "31,5"}, {"pump": {"rpm": 0}}, {"fan": {"rpm": 0}},
        {"fan": {"rpm": -10}}, {"fan": {"rpm": True}}, {"fan": {"rpm": "abc"}},
        {"pump": {"rpm": NAN, "pct": INF}}, {"pump": 5}, {"pump": {"rpm": None}},
        {"coolant": [1]}, {"flow_lh": "1e2"}, {"pump": {"watt": -0.0}},
        {"fan": {"rpm": NAN}}, {"fan": {"rpm": 1e-9}},
    ]
    d5_cases = [[s] for s in d5_snaps]
    ensure(rng, d5_cases, 48, lambda r: [r.choice([
        {"coolant": r.choice([30.0, None, "31,5", True]),
         "pump": {"rpm": r.choice([0, 2000, None, "x"]),
                  "pct": r.choice([50, None]), "watt": r.choice([10.5, -1])},
         "fan": {"rpm": r.choice([0, 800, None])},
         "flow_lh": r.choice([80.0, None])},
        r.choice(d5_snaps[5:])])])
    run(rec, H + "d5next_keys", d5_cases, lambda snap: rog_lcd.d5next_keys(snap))

    # ---- _key_parts / _raw_value
    kp_pool = [
        None, "", " ", "CPU / Load", "[HWiNFO] CPU / T_Sensor", "[HWiNFO-REG] Nuvoton / T_Sensor",
        "[Cơ bản] CPU / Load", "[Tự đọc] RAM / Used", "[D5 NEXT] Nhiệt độ nước",
        "[LEAKSHIELD] Áp suất", "[Tổng hợp] Nhiệt nước làm mát", "CPU/Load", "a / b / c",
        "[a] b / c", "[a]  b  /  c ", "[a] / b", "[] / x", "[x", "x]", "[x] / ",
        " / ", "a / ", " / b", "[HWiNFO] / ", "A / B / C / D", "[Pref] A / B",
        "[D5 NEXT]  Lưu lượng", "[Leak] Nhiệt độ 1", "đỏ / Đỏ", "ĐỎ / X",
        5, 0, True, False, [], [1, 2], {}, {"a": 1}, 2.5, NAN,
    ]
    run(rec, H + "_key_parts", [(v,) for v in kp_pool] * 1,
        lambda key: rog_lcd._key_parts(key))
    run(rec, H + "_key_parts", [(v,) for v in kp_pool[:20]] * 2,
        lambda key: rog_lcd._key_parts(key))
    raw_pool = [None, 5, "abc", True, [], {}, [1], [1, 2], [], ["a", "b"], (1,), (1, 2),
                [None], {"a": 1}, NAN, -0.0]
    run(rec, H + "_raw_value", [(v,) for v in raw_pool] * 3,
        lambda raw: rog_lcd._raw_value(raw))

    # ---- find_water_key
    base_data = {
        "[HWiNFO] Nuvoton / T_Sensor": [37.5, "°C"],
        "[HWiNFO] CPU / CPU Package": [50.0, "°C"],
        "[Cơ bản] CPU / Load": [20.0, "%"],
        "[HWiNFO-REG] Nuvoton / T_Sensor": [36.0, "°C"],
        "[Tự đọc] Water / Water Temperature": [35.0, "°C"],
        VVATER: [30.0, "°C"],
        "[HWiNFO] Water / Nhiệt độ nước": [34.0, "°C"],
        "[HWiNFO] Water / Nhiệt độ nước làm mát": [33.0, "°C"],
    }
    wk_cases = []
    src_pool = ["auto", " auto ", "", None, 0, "T_Sensor", "[HWiNFO] Nuvoton / T_Sensor",
                "[HWiNFO] Water / Nhiệt độ nước", "Nhiệt độ nước", "missing", 5, True,
                "AUTO", "T_SENSOR"]
    for i in range(56):
        d = copy.deepcopy(base_data)
        mode = i % 8
        if mode == 1:
            d.pop("[HWiNFO] Nuvoton / T_Sensor")
        elif mode == 2:
            d.pop("[HWiNFO] Nuvoton / T_Sensor")
            d.pop("[HWiNFO-REG] Nuvoton / T_Sensor")
        elif mode == 3:
            for k in list(d):
                if "t_sensor" in k.lower() or "T_Sensor" in k:
                    d.pop(k)
        elif mode == 4:
            d = {k: None for k in d}
        elif mode == 5:
            d = {k: v for k, v in d.items() if "water" not in k.lower()
                 and "nước" not in k.lower()}
        elif mode == 6:
            d[VVATER] = [30.0, "°C"]
        elif mode == 7:
            d = {"[HWiNFO] Nuvoton / T_SENSOR": [40.0, "°C"], "x / y": 5}
        if i % 9 == 0:
            d = 5
        wk_cases.append([d, src_pool[i % len(src_pool)]])
    run(rec, H + "find_water_key", wk_cases,
        lambda data, source: rog_lcd.find_water_key(data, source))

    # ---- guess_unit / norm_unit / join_unit / format_value
    gu_pool = [
        None, "", "CPU / Temp", "cpu_temp", "Tctl", "Tdie", "Nhiệt độ", "hot spot", "hotspot",
        "GPU Power", "PPT", "watt", "Công suất", "CPU Load", "usage", "Utilization",
        "Core Clock", "MHz", "mhz", "Fan RPM", "fan", "Vcore", "Volt", "voltage",
        VCPU, VRAM, VVATER, VFPS, "RAM / Used", "GPU / Temp", "TEMP", "Temp",
        "cpu / clock", "Memory", "Đỏ", "đỏ", "RPM", "°C", 5, 0, True, False, [], {},
        ["temp"], {"a": 1}, 2.5, NAN,
    ]
    run(rec, H + "guess_unit", [(v,) for v in gu_pool], lambda key: rog_lcd.guess_unit(key))

    unit_pool = ["", " ", "C", "°C", "Â°C", "Â°C ", "Ã‚Â°C", "c", "degC", "deg C", "DEGC",
                 "degCx", "℃", "℉", "F", " C ", "MHz", "mhz", "°C ", "°c", "Celsius",
                 "deg", "°", "%", "W", "RPM", "V", "x", None, 5, 0, True, False, [], {},
                 ["°C"]]
    nu_cases = []
    key_pool = ["", "CPU / Temp", "GPU / Power", "x", "Fan", VCPU, None, 5]
    for i in range(48):
        nu_cases.append([unit_pool[i % len(unit_pool)], key_pool[i % len(key_pool)]])
    ensure(rng, nu_cases, 56, lambda r: [
        r.choice(unit_pool), r.choice(key_pool)])
    run(rec, H + "norm_unit", nu_cases, lambda unit, key: rog_lcd.norm_unit(unit, key))

    num_pool = [0, 1, 49, 49.0, 49.5, -1, 3.14159, 1e18, NAN, INF, NINF, NZERO, True, False,
                "49", "abc", None, [1], {}, 2.5]
    join_units = [None, "", " ", "°C", "%", "°C ", "W", "RPM", " C", "x", "°", 0, 5,
                  True, False, [], [1], ["°C"], ["x"], {"a": 1}, NAN, "đỏ"]
    ju_cases = []
    for i in range(56):
        ju_cases.append([num_pool[i % len(num_pool)], join_units[i % len(join_units)]])
    run(rec, H + "join_unit", ju_cases, lambda num, unit: rog_lcd.join_unit(num, unit))
    ju_cases2 = []
    for i in range(44):
        ju_cases2.append([num_pool[(i * 3) % len(num_pool)],
                          join_units[(i * 5 + 1) % len(join_units)]])
    run(rec, H + "join_unit", ju_cases2, lambda num, unit: rog_lcd.join_unit(num, unit))

    fmt_pool = ["{:.0f}", "{:.1f}", "{:.2f}", "{:d}", "{:x}", "{:X}", "{:b}", "{:o}",
                "{:.3e}", "{:+.1f}", "{:8.2f}", "{:<8.1f}", "{:>8}", "{:^8}",
                "{:,.1f}", "{:%}", "{:s}", "{}", "plain", "", None, 5, "{{}}",
                "{0:.1f} {0:.1f}", "{:.0f} {:.1f}", "{:-.1f}", "{: .1f}", "{:+.2e}",
                "{:08.1f}", "{:@>6}", "{:*^7.1f}", "{:5}", "{:5s}", "{:>5}", "{:.0%}",
                "{:c}", "{:n}", "{:_}", "{:,}", "{:#x}", "{:#b}", "{:e}"]
    fv_vals = [0, 1, 49, 49.0, 49.5, -1, 3.14159, 1e18, NAN, INF, NINF, NZERO, True,
               False, "49", "abc", None, [1], {}, 2.5, 1234567.5, -0.0, 10 ** 18]
    fv_cases = []
    for i in range(56):
        fv_cases.append([fv_vals[i % len(fv_vals)], unit_pool[i % len(unit_pool)],
                         fmt_pool[i % len(fmt_pool)], key_pool[i % len(key_pool)]])
    ensure(rng, fv_cases, 64, lambda r: [
        r.choice(fv_vals), r.choice(unit_pool), r.choice(fmt_pool), r.choice(key_pool)])
    run(rec, H + "format_value", fv_cases,
        lambda val, unit, fmt, key: rog_lcd.format_value(val, unit, fmt, key))

    # ---- _virtual(hw)
    hw_pool = [
        {},
        {"CPU / CPU (Tctl/Tdie)": [55.0, "°C"]},
        {"CPU / CPU Package": [50.0, "°C"]},
        {"CPU / CPU Tctl": [49.0, "°C"]},
        {"CPU / CPU Die (average)": [48.0, "°C"]},
        {"CPU / CPU (Tctl/Tdie)": [55.0, "F"], "CPU / CPU Package": [50.0, "°C"]},
        {"CPU / CPU (Tctl/Tdie)": [55.0, "%"], "CPU / CPU Package": [50.0, "°C"]},
        {"CPU / CPU Package": [50.0, "°C"], "CPU / CPU Tctl": [49.0, "°C"]},
        {"CPU / XCPU Package": [50.0, "°C"]},
        {"s / CPU Package": [50.0, "°C"]},
        {"CPU / CPU Package ": [50.0, "°C"]},
        {"RAM / SPD Hub Temperature": [38.0, "°C"]},
        {"DIMM / DIMM 0 Temperature": [39.0, "°C"]},
        {"DIMM 0 / Temperature": [40.0, "°C"]},
        {"SPD / SPD Hub Temperature": [45.0, "°C"]},
        {"RAM / SPD Hub Temperature": [150.0, "°C"]},
        {"RAM / SPD Hub Temperature": [0.0, "°C"]},
        {"RAM / SPD Hub Temperature": [-1.0, "°C"]},
        {"RAM / SPD Hub Temperature": [36.0, "F"]},
        {"RAM / SPD Hub Temperature": [36.0, "°C"], "DIMM / DIMM 1 Temperature": [40.0, "°C"]},
        {"DIMM / DIMM 1 Temperature": [42.0, "°C"], "RAM / SPD Hub Temperature": [38.0, "°C"]},
        {"RAM / SPD Hub Temperature": [NAN, "°C"]},
        {"RAM / SPD Hub Temperature": [True, "°C"]},
        {"RAM / SPD Hub Temperature": [None, "°C"]},
        {"RAM / SPD Hub Temperature": ["36", "°C"]},
        {"RAM / SPD Hub Temperature": [36.0, None]},
        {"CPU / CPU Package": [50.0, "°C"], "RAM / SPD Hub Temperature": [38.0, "°C"]},
        {"RAM / SPD Hub Temperature": [37.5, "°C"], "DIMM / DIMM 0 Temperature": [37.5, "°C"]},
    ]
    hw_cases = [[copy.deepcopy(m)] for m in hw_pool]
    ensure(rng, hw_cases, 48, lambda r: [{
        r.choice(["CPU / CPU Package", "CPU / CPU (Tctl/Tdie)", "RAM / SPD Hub Temperature",
                  "DIMM / DIMM 0 Temperature", "DIMM / Temperature"]):
            [r.choice([r.uniform(20, 80), r.choice([0, 150, 149.9, NAN, True])]),
             r.choice(["°C", "C", "F", "%"])]
        for _ in range(r.randint(0, 3))}])
    run(rec, H + "_virtual", hw_cases, lambda hw: rog_lcd.SensorHub._virtual(hw))

    # ---- SensorHub.read
    basic0 = {"CPU / Load": [12.5, "%"], "CPU / Clock": [4500, "MHz"],
              "RAM / Used": [10.5, "GB"], "RAM / Load": [40, "%"],
              "GPU / Temp": [50, "°C"], "GPU / Load": [30, "%"], "GPU / Power": [120, "W"],
              "GPU / Clock": [2800, "MHz"], "GPU / VRAM Used": [4.0, "GB"]}
    hw0 = {"CPU / CPU (Tctl/Tdie)": [55.0, "°C"], "CPU / CPU Package": [50.0, "°C"],
           "RAM / SPD Hub Temperature": [38.0, "°C"],
           "Nuvoton / T_Sensor": [37.0, "°C"]}
    reg0 = {"Nuvoton / T_Sensor": [36.5, "°C"], "CPU / CPU Package": [48.0, "°C"]}
    lhm0 = {"CPU / Load": [20.0, "%"], "CPU / Clock": [4400, "MHz"],
            "CPU / CPU Package": [52.0, "°C"], "RAM / SPD Hub Temperature": [37.0, "°C"]}
    leak0 = {"pressure_mbar": 120.5, "temp1": 30.0, "connected": True}
    d50 = {"coolant": 32.0, "pump": {"rpm": 2100, "pct": 50, "watt": 12.0},
           "fan": {"rpm": 800}, "flow_lh": 80.0}
    sh_cases = []
    for i in range(56):
        inp = {
            "basic": basic0 if i % 2 == 0 else None,
            "hw": hw0 if i % 3 != 1 else None,
            "reg": reg0 if i % 4 == 0 else None,
            "lhm": lhm0 if i % 5 == 0 else None,
            "lhm_virtual": {"cpu": [48.0, "°C"], "ram": [36.0, "°C"]} if i % 5 == 0 else None,
            "leak": leak0 if i % 3 != 2 else None,
            "d5": d50 if i % 4 != 3 else None,
            "fps": [60.0, None, "x", NAN, True, 0][i % 6],
            "water_source": ["auto", " auto ", "Nuvoton / T_Sensor", "[HWiNFO] Nuvoton / T_Sensor",
                             "missing", "", None, 0, 5, " T_Sensor "][i % 10],
        }
        if i % 7 == 0:
            inp["hw"] = {}
        if i % 8 == 0:
            inp["basic"] = {}
        if i % 9 == 0:
            inp["leak"] = {"pressure_mbar": "abc"}
        if i % 11 == 0:
            inp["water_source"] = 5
        sh_cases.append([inp])
    ensure(rng, sh_cases, 64, lambda r: [{
        "basic": r.choice([None, {}, {"CPU / Load": [r.uniform(0, 100), "%"]}]),
        "hw": r.choice([None, {}, hw0, {"RAM / SPD Hub Temperature": [r.uniform(30, 60), "°C"]}]),
        "reg": r.choice([None, {}, reg0]),
        "lhm": r.choice([None, {}, {"CPU / CPU Package": [r.uniform(30, 80), "°C"]}]),
        "lhm_virtual": r.choice([None, {}, {"cpu": [r.uniform(30, 80), "°C"]}]),
        "leak": r.choice([None, {}, leak0, {"pressure_mbar": r.choice([100, "x", None])}]),
        "d5": r.choice([None, {}, d50]),
        "fps": r.choice([None, 60.0, 0, "x", NAN]),
        "water_source": r.choice(["auto", "", None, "Nuvoton / T_Sensor", 5]),
    }])
    run(rec, H + "SensorHub.read", sh_cases, _call_sensor_hub_read)

    # ---- BasicSensors.read
    ps_full = {"cpu_percent": 12.5, "cpu_freq": {"current": 4500},
               "vm": {"used": 10 * 1024**3, "percent": 40.0}}
    nv_full = {"temp": 50, "load": 30, "power": 120000, "clock": 2800,
               "vram_used": 4 * 1024**3}
    bs_cases = []
    for i in range(48):
        ps = copy.deepcopy(ps_full) if i % 3 != 0 else None
        nv = copy.deepcopy(nv_full) if i % 4 != 0 else None
        if ps is not None:
            if i % 5 == 1:
                ps["cpu_freq"] = None
            if i % 6 == 2:
                ps["cpu_percent"] = "abc"
            if i % 7 == 3:
                ps["vm"] = {"used": "1 GB", "percent": 40}
            if i % 8 == 4:
                ps["vm"] = {"used": 1024, "percent": "x"}
            if i % 9 == 5:
                ps["cpu_percent"] = True
            if i % 10 == 6:
                ps["cpu_freq"] = {"current": "4500"}
            if i % 11 == 7:
                ps["vm"] = {"used": NAN, "percent": 50}
        if nv is not None:
            if i % 5 == 2:
                nv["temp"] = None
            if i % 6 == 3:
                nv["power"] = None
            if i % 7 == 4:
                nv["power"] = "120000"
            if i % 8 == 5:
                nv["load"] = None
            if i % 9 == 6:
                nv["vram_used"] = None
            if i % 10 == 7:
                nv["clock"] = "2800"
        bs_cases.append([{"ps": ps, "nv": nv}])
    ensure(rng, bs_cases, 56, lambda r: [{
        "ps": r.choice([None, {"cpu_percent": r.choice([12.5, 0, 100, "x", True]),
                               "cpu_freq": r.choice([None, {"current": 4500},
                                                     {"current": "4500"}]),
                               "vm": {"used": r.choice([1024, 10 * 1024**3, "1 GB", NAN]),
                                      "percent": r.choice([40, 0, 100, "x"])}}]),
        "nv": r.choice([None, {"temp": r.choice([50, None, "x"]),
                               "load": r.choice([30, None]),
                               "power": r.choice([120000, None, "x"]),
                               "clock": r.choice([2800, None]),
                               "vram_used": r.choice([4 * 1024**3, None])}])}])
    run(rec, H + "BasicSensors.read", bs_cases, _call_basic_read)

    # ---- _absorb_clock / _absorb_power
    ac_cases = []
    data_pool = [
        {}, {"[Tự đọc] CPU / Clock": [4500, "MHz"]},
        {"CPU / Clock": [4400, "MHz"]}, {"[Cơ bản] CPU / Clock": [4300, "MHz"]},
        {"[Tự đọc] CPU / Clock": [4500, "MHz"], "CPU / Clock": [4400, "MHz"]},
        {"CPU / Clock": [None, "MHz"], "[HWiNFO] CPU / Core Clocks (avg)": [4600, "MHz"]},
        {"[Tự đọc] CPU / Clock": [50, "MHz"], "[HWiNFO] CPU / Core Clocks (avg)": [4600, "MHz"]},
        {"[Tự đọc] CPU / Clock": ["4500", "MHz"]},
        {"[Tự đọc] CPU / Clock": ["abc", "MHz"]},
        {"[Tự đọc] CPU / Clock": 4500}, {"[Tự đọc] CPU / Clock": []},
        {"[Tự đọc] CPU / Clock": [None, "MHz"]},
        {"CPU / Clock": [5000, "MHz"], "x": 1},
        {"[HWiNFO] CPU / Core Clocks (avg)": [4700, "MHz"]},
        {"[HWiNFO] X / Core Clocks (avg)": [4800, "MHz"]},
        {"[HWiNFO] CPU / Core Clocks (avg)": [None, "MHz"]},
        {"[Tự đọc] CPU / Clock": [NAN, "MHz"]},
        {"[Tự đọc] CPU / Clock": [INF, "MHz"]},
        {"[Tự đọc] CPU / Clock": [True, "MHz"]},
        {"[Tự đọc] CPU / Clock": [101, "MHz"]},
        {"[Tự đọc] CPU / Clock": [100, "MHz"]},
        {"[Tự đọc] CPU / Clock": [100.1, "MHz"]},
        {"[Tự đọc] CPU / Clock": [1e18, "MHz"]},
        None, 5, "abc", [],
    ]
    for i in range(48):
        st = {"cpu_clock": [None, 4500, 4400.0, "4500"][i % 4],
              "cpu_clock_ts": [0.0, 1699999990.0, 1700000000.0][i % 3]}
        ac_cases.append([st, copy.deepcopy(data_pool[i % len(data_pool)]),
                         1700000000.0 + (i % 5) * 0.25])
    ensure(rng, ac_cases, 56, lambda r: [
        {"cpu_clock": r.choice([None, r.uniform(1000, 5000)]),
         "cpu_clock_ts": r.choice([0.0, r.uniform(1699999900, 1700000000)])},
        r.choice(data_pool[:20]),
        r.choice([1700000000.0, 1700000005.0])])
    run(rec, H + "_absorb_clock", ac_cases, _call_absorb_clock, mutating=True)

    ap_cases = []
    ap_data = [
        {}, {"[Tự đọc] CPU / Package Power": [65.0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [70.0, "W"]},
        {"[Tự đọc] CPU / Package Power": [65.0, "W"],
         "[Tự đọc] iGPU / Package Power": [10.0, "W"]},
        {"[D5 NEXT] CPU / Package Power": [65.0, "W"]},
        {"CPU / Package Power": [65.0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [65.0, "W"],
         "[HWiNFO] CPU / Core Power": [20.0, "W"]},
        {"[HWiNFO] CPU / Core Package Power": [65.0, "W"]},
        {"[HWiNFO] CPU / SoC Power": [65.0, "W"]},
        {"[HWiNFO] CPU / PPT": [65.0, "W"]},
        {"[HWiNFO] CPU / Limit": [65.0, "W"]},
        {"[HWiNFO] CPU / Accumulated": [65.0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [65.0, "W"],
         "[HWiNFO] CPU / Package Power": [55.0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [None, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": ["65,5", "W"]},
        {"[HWiNFO] CPU / CPU Package Power": ["abc", "W"]},
        {"[HWiNFO] CPU / CPU Package Power": 65},
        {"[HWiNFO] CPU / CPU Package Power": [-5, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [1000, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [1000.1, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [NAN, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [INF, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [True, "W"]},
        None, 5, "abc", [],
    ]
    for i in range(48):
        st = {"cpu_power": [None, 60.0, "60"][i % 3],
              "cpu_power_ts": [0.0, 1699999990.0, 1700000000.0][i % 3]}
        ap_cases.append([st, copy.deepcopy(ap_data[i % len(ap_data)]),
                         1700000000.0 + (i % 5) * 0.25])
    ensure(rng, ap_cases, 56, lambda r: [
        {"cpu_power": r.choice([None, r.uniform(10, 200)]),
         "cpu_power_ts": r.choice([0.0, r.uniform(1699999900, 1700000000)])},
        r.choice(ap_data[:24]),
        r.choice([1700000000.0, 1700000005.0])])
    run(rec, H + "_absorb_power", ap_cases, _call_absorb_power, mutating=True)

    # ---- _led_water_temp
    lw_cases = []
    hist_pool = [
        [], [[1000.0, 30.0]], [[1000.0, 30.0], [1009.9, 31.0]],
        [[1000.0, 30.0], [990.0, 29.0]], [[1000.0, NAN]], [[1000.0, INF]],
        [[1000.0, 30.0], [1010.1, 32.0]], [[1000.0, 30.0], [1009.9, 32.0]],
        [[995.0, 29.0]], [[1005.0, 32.0]], [[1000.0, "abc"]], [[1000.0, None]],
        [[1000]], [[1000.0, 30.0, 40.0]], [{"a": 1}], [["abc", 30]], [[None, 30]],
        [[1000.0, -0.0]], [[1000.0, True]], [[1000.0, "30.5"]],
    ]
    now_pool = [1000.0, 1005.0, 1009.9, 1010.0, 1010.1, 995.0, 0.0, -5.0, "1000",
                " 1000.5 ", "abc", "", NAN, INF, NINF, NZERO, True, False, None,
                10 ** 18]
    for i in range(56):
        lw_cases.append([{"water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)])},
                         now_pool[i % len(now_pool)]])
    ensure(rng, lw_cases, 64, lambda r: [
        {"water_hist": [[1000.0 + r.uniform(-20, 20), r.uniform(-10, 100)]]},
        r.choice([1000, 1005, 1020, "1000", NAN])])
    run(rec, H + "_led_water_temp", lw_cases, _call_led_water_temp)

    # ---- _read_led_temp
    applied_pool = [
        _filled_applied(),
        {"mb_led": {"temp": {"source": "cpu"}}},
        {"mb_led": {"temp": {"source": "gpu"}}},
        {"mb_led": {"temp": {"source": "water"}}},
        {"mb_led": {"temp": {"source": "max"}}},
        {"mb_led": {"temp": {"source": " GPU "}}},
        {"mb_led": {"temp": {"source": ""}}},
        {"mb_led": {"temp": {"source": None}}},
        {"mb_led": {"temp": None}},
        {"mb_led": {}},
        {}, None, 5,
    ]
    src_arg_pool = [None, "cpu", "gpu", "water", "max", "GPU", " Water ", "", " ", 5,
                    True, False, [], "x"]
    cpu_temps = [None, 45.0, 0.0, "45", NAN, True, False]
    temp_ts_pool = [0.0, 1699999990.0, 1700000000.0]
    gpu_pool = [None, {}, {"temp": 55.0}, {"temp": None}, {"temp": "55"},
                {"temp": NAN}, {"temp": True}, {"temp": [1]}]
    hub_pool = [
        {}, {VCPU: [50.0, "°C"]}, {VCPU: [None, "°C"]}, {VCPU: ["50", "°C"]},
        {VCPU: [NAN, "°C"]}, {VCPU: [True, "°C"]}, {VCPU: 50}, {VCPU: [50]},
        {VCPU: [50.0, "°C", 1]}, None, 5,
    ]
    rl_cases = []
    for i in range(56):
        st = {
            "applied": copy.deepcopy(applied_pool[i % len(applied_pool)]),
            "water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)]),
            "gpu_sample": copy.deepcopy(gpu_pool[i % len(gpu_pool)]),
            "hub_data": copy.deepcopy(hub_pool[i % len(hub_pool)]),
            "cpu_temp": cpu_temps[i % len(cpu_temps)],
            "ram_temp": None,
            "temp_ts": temp_ts_pool[i % len(temp_ts_pool)],
            "leak_snap": None,
            "d5_snap": None,
        }
        rl_cases.append([st, src_arg_pool[i % len(src_arg_pool)],
                         1700000000.0 + (i % 4) * 5.0])
    ensure(rng, rl_cases, 64, lambda r: [
        {"applied": copy.deepcopy(r.choice(applied_pool[:8])),
         "water_hist": copy.deepcopy(r.choice(hist_pool[:12])),
         "gpu_sample": copy.deepcopy(r.choice(gpu_pool)),
         "hub_data": copy.deepcopy(r.choice(hub_pool[:8])),
         "cpu_temp": r.choice([None, r.uniform(20, 80)]),
         "ram_temp": None,
         "temp_ts": r.choice([0.0, 1699999990.0, 1700000000.0]),
         "leak_snap": None, "d5_snap": None},
        r.choice(src_arg_pool),
        r.choice([1700000000.0, 1700000005.0, 1700000020.0])])
    run(rec, H + "_read_led_temp", rl_cases, _call_read_led_temp, mutating=True)

    # ---- _read_fan_temps
    ft_cases = []
    ssd_pool = [
        None, {"storage_ts": 1699999990.0, "storage": [{"temp": 40.0}]},
        {"storage_ts": 1700000000.0, "storage": [{"temp": 40.0}, {"temp": 45.0}]},
        {"storage_ts": 1699999970.0, "storage": [{"temp": 50.0}]},
        {"storage_ts": 1699999995.0, "storage": []},
        {"storage_ts": 1699999995.0, "storage": [{"temp": None}, {"temp": 42.0}]},
        {"storage_ts": 0.0, "storage": [{"temp": 50.0}]},
        {"storage_ts": True, "storage": [{"temp": 50.0}]},
        {"storage_ts": 1699999995.0, "storage": [{"name": "x"}, {"temp": 44.0}]},
        {"storage_ts": 1699999995.0, "storage": [5, {"temp": 44.0}]},
        {"storage_ts": 1699999995.0, "storage": "abc"},
    ]
    leak_pool = [None, {}, {"pressure_mbar": 120.0}, {"pressure_mbar": 100.0},
                 {"pressure_mbar": None}, {"connected": True}]
    for i in range(56):
        st = {
            "applied": copy.deepcopy(applied_pool[i % len(applied_pool)]),
            "water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)]),
            "water_alarm": [None, {"type": "temp", "message": "nóng"}][i % 2],
            "hub_data": copy.deepcopy(hub_pool[i % len(hub_pool)]),
            "cpu_temp": cpu_temps[i % len(cpu_temps)],
            "ram_temp": [None, 38.0, "38"][i % 3],
            "temp_ts": temp_ts_pool[i % len(temp_ts_pool)],
            "gpu_sample": copy.deepcopy(gpu_pool[i % len(gpu_pool)]),
            "ssd": copy.deepcopy(ssd_pool[i % len(ssd_pool)]),
            "leak_snap": copy.deepcopy(leak_pool[i % len(leak_pool)]),
            "d5_snap": None,
            "logs": [],
        }
        ft_cases.append([st, 1700000000.0 + (i % 5) * 4.0])
    ensure(rng, ft_cases, 64, lambda r: [
        {"applied": copy.deepcopy(r.choice(applied_pool[:8])),
         "water_hist": copy.deepcopy(r.choice(hist_pool[:12])),
         "water_alarm": r.choice([None, {"type": "temp", "message": "x"}]),
         "hub_data": copy.deepcopy(r.choice(hub_pool[:8])),
         "cpu_temp": r.choice([None, r.uniform(20, 80)]),
         "ram_temp": r.choice([None, 38.0]),
         "temp_ts": r.choice([0.0, 1699999990.0, 1700000000.0]),
         "gpu_sample": copy.deepcopy(r.choice(gpu_pool)),
         "ssd": copy.deepcopy(r.choice(ssd_pool)),
         "leak_snap": copy.deepcopy(r.choice(leak_pool)),
         "d5_snap": None, "logs": []},
        r.choice([1700000000.0, 1700000005.0, 1700000020.0])])
    run(rec, H + "_read_fan_temps", ft_cases, _call_read_fan_temps, mutating=True)

    # ---- _water_tel
    wt_cases = []
    snap_pool = [
        None, {}, {"connected": True, "pressure_mbar": 120.0},
        {"connected": False, "pressure_mbar": 120.0},
        {"connected": True, "pressure_mbar": None},
        {"connected": 1, "pressure_mbar": "120"}, {"connected": 0, "pressure_mbar": 50},
        {"connected": "yes", "pressure_mbar": 0}, 5, "abc", [],
        {"connected": True, "pressure_mbar": NAN},
        {"connected": True, "pressure_mbar": 10 ** 18},
    ]
    alarm_pool = [None, {}, {"type": "temp", "message": "x"}, {"type": "pressure"},
                  {"message": "x"}, "abc", 5, []]
    for i in range(56):
        snap = ({"connected": True, "pressure_mbar": 120.0} if i % 2 == 0
                else snap_pool[i % len(snap_pool)])
        st = {
            "water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)]),
            "water_alarm": copy.deepcopy(alarm_pool[i % len(alarm_pool)]),
            "leak_snap": copy.deepcopy(snap),
        }
        wt_cases.append([st, 1700000000.0 + (i % 5) * 3.0])
    ensure(rng, wt_cases, 64, lambda r: [
        {"water_hist": copy.deepcopy(r.choice(hist_pool[:12])),
         "water_alarm": copy.deepcopy(r.choice(alarm_pool)),
         "leak_snap": copy.deepcopy(r.choice(snap_pool))},
        r.choice([1700000000.0, 1700000005.0, 1700000012.0])])
    run(rec, H + "_water_tel", wt_cases, _call_water_tel)

    # ---- _water_temp_sources
    ws_data_pool = [
        {}, {"[HWiNFO] Nuvoton / T_Sensor": [37.5, "°C"]},
        {"[HWiNFO] Nuvoton / T_Sensor": [37.5, "F"]},
        {"[HWiNFO] Nuvoton / T_Sensor": [37.5, "C"]},
        {"[HWiNFO] Nuvoton / T_Sensor": [37.5, "°c"]},
        {"[HWiNFO-REG] Nuvoton / T_Sensor": [36.0, "°C"]},
        {"Nuvoton / T_Sensor": [36.0, "°C"]},
        {VVATER: [30.0, "°C"]},
        {"[Tự đọc] CPU / CPU Package": [50.0, "°C"]},
        {"[Cơ bản] CPU / Load": [20.0, "%"]},
        {"[HWiNFO] S / T_SENSOR": [40.0, "°C"]},
        {"[HWiNFO] S / T_Sensor": [40.0, "°C"], "[HWiNFO] A / T_Sensor": [39.0, "°C"]},
        {"[HWiNFO] S / T_Sensor": [None, "°C"]},
        {"[HWiNFO] S / T_Sensor": ["40", "°C"]},
        {"[HWiNFO] S / T_Sensor": ["abc", "°C"]},
        {"[HWiNFO] S / T_Sensor": [NAN, "°C"]},
        {"[HWiNFO] S / T_Sensor": [INF, "°C"]},
        {"[HWiNFO] S / T_Sensor": [40.0, None]},
        {"[HWiNFO] S / T_Sensor": [40.0, 5]},
        {"[HWiNFO] S / T_Sensor": 40.0},
        {"[HWiNFO] S / T_Sensor": [40.0]},
        {"[HWiNFO] S / T_Sensor": [40.0, "°C", 1]},
        {"[HWiNFO] S / T_Sensor": [40.126, "°C"]},
        {"[HWiNFO] S / T_Sensor": [-0.0, "°C"]},
        {"[HWiNFO] S / T_Sensor": [True, "°C"]},
        {"[HWiNFO] S / T_Sensor": [40.0, "°C"], "x": [1, "°C"]},
        {"x": [1, "°C"], "[HWiNFO] S / T_Sensor": [40.0, "°C"]},
        {"[A] B / C": [40.0, "°C"]}, {"[]": [40.0, "°C"]},
        {"[A] T_Sensor": [40.0, "°C"]}, {"[A]": [40.0, "°C"]},
        {"[HWiNFO] A / B / T_Sensor": [40.0, "°C"]},
        {"[HWiNFO] S / T_Sensor": [40.0, "Â°C"]},
        {"[HWiNFO] S / T_Sensor": [40.0, "degC"]},
        None, 5, "abc", [],
    ]
    ws_cases = [[copy.deepcopy(d)] for d in ws_data_pool]
    ensure(rng, ws_cases, 48, lambda r: [{
        r.choice(["[HWiNFO] S / T_Sensor", "[HWiNFO] S / Temp", "[X] A / B",
                  "CPU / Temp", "a / b", ""]):
        [r.choice([r.uniform(0, 90), None, "40", NAN, True]),
         r.choice(["°C", "C", "F", "%", None, "degC"])]
        for _ in range(r.randint(0, 3))}])
    run(rec, H + "_water_temp_sources", ws_cases,
        lambda data: astryx_api.AstryxController._water_temp_sources(data))

    # ---- _update_water
    uw_cases = []
    hub_water_pool = [
        {}, {VVATER: [30.0, "°C"]}, {VVATER: [30.126, "°C"]},
        {VVATER: [None, "°C"]}, {VVATER: None}, {VVATER: 30.0},
        {VVATER: ["30", "°C"]}, {VVATER: [NAN, "°C"]}, {VVATER: [INF, "°C"]},
        {VVATER: [True, "°C"]}, {VVATER: [30.0]}, {VVATER: [30.0, "°C", 1]},
        {"Nuvoton / T_Sensor": [37.5, "°C"]},
        {"[HWiNFO] Nuvoton / T_Sensor": [38.0, "°C"]},
        {"T_Sensor": [37.5, "°C"]},
        {"[HWiNFO] Nuvoton / T_Sensor": None, "T_Sensor / T_Sensor": [35.0, "°C"]},
        None, 5, "abc", [],
    ]
    uw_leak_pool = [
        None, {}, {"pressure_mbar": 120.0}, {"pressure_mbar": None},
        {"pressure_mbar": "120"}, {"pressure_mbar": 10}, {"pressure_mbar": -700.0},
    ]
    uw_alarm_pool = [None, {}, {"type": "temp", "message": "Nóng!"},
                     {"type": "pressure", "message": "Áp thấp"}, {"type": "temp"},
                     "abc", 5]
    for i in range(56):
        st = {
            "applied": copy.deepcopy(applied_pool[i % len(applied_pool)]),
            "hub_data": copy.deepcopy(hub_water_pool[i % len(hub_water_pool)]),
            "water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)]),
            "water_alarm": copy.deepcopy(uw_alarm_pool[i % len(uw_alarm_pool)]),
            "leak_snap": copy.deepcopy(uw_leak_pool[i % len(uw_leak_pool)]),
            "d5_snap": None,
            "logs": [],
        }
        hd = copy.deepcopy(hub_water_pool[(i * 3) % len(hub_water_pool)])
        if i % 9 == 0:
            hd = None
        uw_cases.append([st, hd, 1700000000.0 + (i % 6) * 2.0])
    ensure(rng, uw_cases, 64, lambda r: [
        {"applied": copy.deepcopy(r.choice(applied_pool[:8])),
         "hub_data": copy.deepcopy(r.choice(hub_water_pool)),
         "water_hist": copy.deepcopy(r.choice(hist_pool)),
         "water_alarm": copy.deepcopy(r.choice(uw_alarm_pool)),
         "leak_snap": copy.deepcopy(r.choice(uw_leak_pool)),
         "d5_snap": None, "logs": []},
        copy.deepcopy(r.choice(hub_water_pool)),
        r.choice([1700000000.0, 1700000001.0, 1700000600.0, 1700000700.0])])
    run(rec, H + "_update_water", uw_cases, _call_update_water, mutating=True)

    # ---- _connection_status
    cs_cases = []
    fan_snap_pool = [
        [], [{"rpm": 1200}], [{"rpm": 0}, {"rpm": 800}], [{"rpm": 50}],
        [{"rpm": 50.1}], [{"rpm": 50.5}], [{"rpm": 51.5}], [{"rpm": True}],
        [{"rpm": False}], [{"rpm": None}], [{"rpm": "1200"}], [{"rpm": NAN}],
        [{"rpm": INF}], [{"rpm": -100}], [{"idx": 0}], [5], [None, {"rpm": 900}],
        [{"rpm": 1200}, {"rpm": 900}], [{"rpm": 1200.4, "idx": 0}],
        [{"rpm": 1200.6}],
    ]
    cfg_pool = [
        {}, {"mode": 4, "brightness": 80}, {"mode": 0, "brightness": 0},
        {"mode": 1, "brightness": 50}, {"mode": 2, "brightness": 100},
        {"mode": 3, "brightness": 30}, {"mode": 5, "brightness": 70},
        {"mode": -1, "brightness": 70}, {"mode": "4", "brightness": "80"},
        {"mode": "abc", "brightness": 80}, {"mode": 4, "brightness": "abc"},
        {"mode": True, "brightness": False}, {"mode": 4.9, "brightness": 80.9},
        {"mode": None, "brightness": None}, None, 5,
    ]
    applied_cs = _filled_applied()
    applied_variants = [
        applied_cs,
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "lcd_mode": 3}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "lcd_mode": 9}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "lcd_mode": -1}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "lcd_mode": "3"}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "lcd_mode": "abc"}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "rgb_sync": False}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "rgb_sync": True,
                                              "rgb_mode": "Wave"}},
        {**copy.deepcopy(applied_cs), "gpu": {**copy.deepcopy(applied_cs["gpu"]), "rgb_sync": False,
                                              "rgb_zones": [{"mode": "Static", "off": False},
                                                            {"mode": "Static", "off": True}]}},
        {**copy.deepcopy(applied_cs), "mb_fan": {"preset": "quiet"}},
        {**copy.deepcopy(applied_cs), "mb_fan": {"preset": "bogus"}},
        {**copy.deepcopy(applied_cs), "mb_led": {"sync": True,
                                                  "all": {"mode": "Rainbow"}}},
        {**copy.deepcopy(applied_cs), "mb_led": {"sync": False}},
    ]
    turzx_pool = [
        {"connected": True, "mode": "stream", "error": ""},
        {"connected": True, "mode": "frames", "error": ""},
        {"connected": True, "mode": "other", "error": ""},
        {"connected": False, "error": "Màn chưa cắm", "mode": ""},
        {"connected": False, "error": "", "mode": ""},
        {"connected": False, "error": None, "mode": ""},
        {"connected": 1, "mode": "stream", "error": "x"},
        {"connected": 0, "mode": "stream", "error": "x"},
        {"connected": True, "mode": "", "error": ""},
        {"connected": True, "mode": None, "error": ""},
        {}, None, 5, "abc",
        {"connected": True, "mode": "stream", "error": "x" * 130},
        {"connected": False, "error": "đỏ" * 130, "mode": ""},
    ]
    gpu_smp_pool = [
        None, {}, {"temp": 50}, {"temp": None}, {"clk": 2800}, {"pw": 120},
        {"temp": 50, "clk": 2800, "pw": 120}, {"temp": 50.6, "clk": 2800.4, "pw": 120.5},
        {"temp": "50"}, {"temp": NAN}, {"temp": True}, {"temp": 50, "clk": None, "pw": None},
        {"temp": None, "clk": "abc", "pw": 100}, 5, "abc", [],
    ]
    for i in range(64):
        st = {
            "applied": copy.deepcopy(applied_variants[i % len(applied_variants)]),
            "cfg": copy.deepcopy(cfg_pool[i % len(cfg_pool)]),
            "fan_snap": copy.deepcopy(fan_snap_pool[i % len(fan_snap_pool)]),
            "gpu_feed_running": [True, False, 1, 0, None, "x"][i % 6],
            "gpu_sample": copy.deepcopy(gpu_smp_pool[i % len(gpu_smp_pool)]),
            "turzx_info": copy.deepcopy(turzx_pool[i % len(turzx_pool)]),
            "lcd_open": [True, False, 1, 0, None][i % 5],
            "aura_open": [True, False, 1, 0][i % 4],
            "fan_open": [False, True, 0, 1][i % 4],
        }
        if i % 3 == 0:
            st.update({
                "applied": copy.deepcopy(applied_cs),
                "cfg": {"mode": 4, "brightness": 80},
                "fan_snap": [{"rpm": 1200}],
                "gpu_sample": {"temp": 50.0, "clk": 2800.0, "pw": 120.0},
                "turzx_info": {"connected": True, "mode": "stream", "error": ""},
                "lcd_open": True, "aura_open": True, "fan_open": True,
            })
        if i % 13 == 0:
            st["turzx_raise"] = True
        cs_cases.append([st])
    ensure(rng, cs_cases, 72, lambda r: [{
        "applied": copy.deepcopy(r.choice(applied_variants)),
        "cfg": copy.deepcopy(r.choice(cfg_pool)),
        "fan_snap": copy.deepcopy(r.choice(fan_snap_pool)),
        "gpu_feed_running": r.choice([True, False]),
        "gpu_sample": copy.deepcopy(r.choice(gpu_smp_pool)),
        "turzx_info": copy.deepcopy(r.choice(turzx_pool[:12])),
        "lcd_open": r.choice([True, False]),
        "aura_open": r.choice([True, False]),
        "fan_open": r.choice([True, False]),
    }])
    run(rec, H + "_connection_status", cs_cases, _call_connection_status, mutating=True)

    # ---- _hub_parts / _hub_num / _find_hub
    tp_pool = list(kp_pool) + ["[Tổng hợp] CPU Package (Tctl/Tdie)",
                                "[Tự đọc] RAM / Used", "CPU / Clock Max",
                                "A / B / C / D", "[HWiNFO] S.m.a.r.t.: Disk / Drive Temperature",
                                "[D5 NEXT] Nhiệt độ nước", "[LEAKSHIELD] Áp suất"]
    run(rec, H + "_hub_parts", [(v,) for v in tp_pool] * 2,
        lambda key: turzx_screen._hub_parts(key))
    hn_pool = list(raw_pool) + [{"value": 5}, {"value": "5", "unit": "x"},
                                ["5", "x"], ["5"], (5, "x"), [True, "x"],
                                {"unit": "x"}, [], [None], [None, "x"]]
    run(rec, H + "_hub_num", [(v,) for v in hn_pool] * 2,
        lambda raw: turzx_screen._hub_num(raw))

    find_hub_pool = [
        {}, {"CPU / Load": [20.0, "%"]}, {"[Tự đọc] CPU / Load": [20.0, "%"]},
        {"[HWiNFO] CPU / CPU Package Power": [65.0, "W"]},
        {"[HWiNFO] CPU / CPU Package Power": [65.0, "W"], "CPU / Package Power": [50.0, "W"]},
        {"[D5 NEXT] Nhiệt độ nước": [32.0, "°C"]},
        {"[LEAKSHIELD] Áp suất": [120.0, "mbar"]},
        {"[Tổng hợp] FPS (game đang chạy)": [60.0, ""]},
        {"[Tổng hợp] FPS (game đang chạy)": [None, ""]},
        {"CPU / Load": 20.0}, {"CPU / Load": None}, {"CPU / Load": []},
        {"CPU / Load": [20.0]}, {"CPU / Load": [20.0, "%", 1]},
        {"A / B": {"value": 5}}, {"A / B / C": [1, "x"]},
        {"[HWiNFO] X": [1, "x"], "[HWiNFO] Y": [2, "y"]},
        {"x": [1, "x"], "CPU / Load": [2, "%"]},
        {"CPU / Load": [1, "%"], "Cpu / Load": [2, "%"]},
        {"[X] / y": 5}, {"": 5}, {" / ": 5},
    ]
    labels_pool = [
        ["load"], ["LOAD"], ["cpu total"], ["package"], ["package power"],
        ["cpu package power"], ["load", "total cpu usage"], ["fps"], ["nhiệt độ nước"],
        [""], [], "load", ["load", 5], 5, None, ["/"], ["cpu"],
    ]
    sp_pool = [None, [], ["cpu"], ["CPU"], ["nuvoton"], ["gpu", "dgpu"], ["cpu", 5],
               "cpu", 5, []]
    pf_pool = [None, [], ["HWiNFO"], ["HWiNFO", "Tự đọc"], ["Tổng hợp"], "HWiNFO",
               ["cpu"], 5]
    fh_cases = []
    for i in range(60):
        fh_cases.append([copy.deepcopy(find_hub_pool[i % len(find_hub_pool)]),
                         copy.deepcopy(labels_pool[i % len(labels_pool)]),
                         copy.deepcopy(sp_pool[i % len(sp_pool)]),
                         copy.deepcopy(pf_pool[i % len(pf_pool)]),
                         [False, True, 1, 0, None, "x"][i % 6]])
    ensure(rng, fh_cases, 72, lambda r: [
        copy.deepcopy(r.choice(find_hub_pool)), copy.deepcopy(r.choice(labels_pool[:12])),
        copy.deepcopy(r.choice(sp_pool)), copy.deepcopy(r.choice(pf_pool)),
        r.choice([False, True])])
    run(rec, H + "_find_hub", fh_cases, _call_find_hub)

    # ---- DataFeed.build
    df_cases = []
    fan_snap_df = [
        [], [{"idx": 0, "rpm": 1200, "pwm": 50, "hw_name": "Fan 1"}],
        [{"idx": 1, "rpm": 800, "pwm": 30, "hw_name": "Pump", "id": 1}],
        [{"idx": 0, "rpm": 0, "pwm": 0}, {"idx": 1, "rpm": 900, "pwm": 40}],
        [{"idx": 2, "rpm": "900", "pwm": "40"}], [{"idx": "0", "rpm": 1000, "pwm": 50}],
        [{"idx": 0, "rpm": 1200, "pwm": None}], [5], [None],
        [{"idx": 0, "rpm": 1200, "pwm": 50, "hw_name": "Nuvoton W_PUMP+"}],
    ]
    df_hub_pool = [
        {}, {VCPU: [50.0, "°C"]}, {VCPU: [50.0, "°C"], VRAM: [38.0, "°C"]},
        {VCPU: [50.0, "°C"], VVATER: [32.0, "°C"]},
        {VCPU: [50.0, "°C"], VVATER: [30.0, "°C"], VFPS: [60.0, ""]},
        {"[HWiNFO] Nuvoton / T_Sensor": [37.5, "°C"]},
        {"[HWiNFO] CPU / CPU Package": [50.0, "°C"]},
        {"[Tự đọc] CPU / Clock": [4500, "MHz"], "[Tự đọc] CPU / Clock Max": [5000, "MHz"]},
        {"[HWiNFO] CPU / Core Clocks (avg)": [4600, "MHz"],
         "[HWiNFO] CPU / Core Clocks Max": [5100, "MHz"]},
        {"[Tự đọc] RAM / Load": [40.0, "%"], "[Tự đọc] RAM / Used": [10.0, "GB"],
         "[Tự đọc] RAM / RAM": [38.0, "°C"]},
        {"[Cơ bản] RAM / Load": [40.0, "%"], "[Cơ bản] RAM / Used": [10.0, "GB"]},
        {"[HWiNFO] Physical Memory / Physical Memory Load": [40.0, "%"],
         "[HWiNFO] Physical Memory / Physical Memory Used": [10240.0, "MB"]},
        {"[HWiNFO] Physical Memory / Physical Memory Used": [5.0, "GB"]},
        {"[D5 NEXT] Nhiệt độ nước": [32.0, "°C"], "[D5 NEXT] Tốc độ bơm": [2100, "RPM"],
         "[D5 NEXT] Mức bơm": [50, "%"], "[D5 NEXT] Công suất bơm": [12.0, "W"],
         "[D5 NEXT] Lưu lượng": [80.0, "l/h"]},
        {"[LEAKSHIELD] Áp suất": [120.0, "mbar"], "[LEAKSHIELD] Nhiệt độ 1": [30.0, "°C"],
         "[LEAKSHIELD] Nhiệt độ 2": [31.0, "°C"], "[LEAKSHIELD] Lưu lượng": [85.0, "l/h"],
         "[LEAKSHIELD] Tốc độ bơm": [2100, "RPM"]},
        {"[HWiNFO] LEAKSHIELD / Flow": [82.0, "l/h"],
         "[HWiNFO] LEAKSHIELD / Temp": [30.0, "°C"],
         "[HWiNFO] LEAKSHIELD / Pressure": [110.0, "mbar"]},
        {"[HWiNFO] Nuvoton / W_PUMP+": [2200, "RPM"]},
        {"[HWiNFO] S.M.A.R.T.: Disk / Drive Temperature": [40.0, "°C"]},
        {"[Tự đọc] SSD / SSD": [40.0, "°C"]},
        {"[Cơ bản] SSD / SSD": [41.0, "°C"]},
        {"[HWiNFO] GPU / GPU Temperature": [55.0, "°C"],
         "[HWiNFO] GPU / GPU Core Load": [30.0, "%"],
         "[HWiNFO] GPU / GPU Power": [120.0, "W"],
         "[HWiNFO] GPU / GPU Memory Usage": [50.0, "%"]},
        {"[HWiNFO] CPU / CPU (Tctl/Tdie)": [52.0, "°C"],
         "[HWiNFO] CPU / CPU Total Usage": [30.0, "%"]},
        {"[HWiNFO] CPU / CPU Package Power": [65.0, "W"]},
        {"[Tự đọc] CPU / Load": [20.0, "%"], "[Cơ bản] CPU / Load": [25.0, "%"]},
        {"[HWiNFO] RAM / DIMM 0 / SPD Hub Temperature": [38.0, "°C"],
         "[HWiNFO] RAM / DIMM 1 / SPD Hub Temperature": [39.0, "°C"]},
        {"[Tự đọc] RAM / Temperature": [36.0, "°C"]},
        {"[Tự đọc] RAM / Load": [40.0, "%"], "[Tự đọc] RAM / Used": [10.0, "GB"],
         "[Tự đọc] Temperature": [38.0, "°C"], "[Tự đọc] DIMM / Temperature": [39.0, "°C"]},
        None, 5, "abc", [],
    ]
    quota_pool = [
        None,
        {"stale": False, "pools": [
            {"id": "claude", "name": "Claude", "buckets": [{"left": 80, "label": "5h"},
                                                           {"left": 20, "label": "Tuần"}]},
            {"id": "gemini", "name": "Gemini", "buckets": [{"left": 50, "label": "Ngày"}]}]},
        {"stale": True, "pools": []},
        {"pools": [{"id": "", "buckets": [{"left": 1}]}]},
        {"pools": [{"id": "x", "name": "X", "buckets": []}]},
        {"pools": [{"id": "claude", "buckets": [{"left": "70", "label": "5h"},
                                                {"left": None, "label": None}]}]},
        {"pools": [{"id": "opencode", "name": "OpenCode",
                    "buckets": [{"left": 10, "label": "Tháng"}, {"left": 20, "label": "Tuần"}]}]},
        {"pools": [{"id": "gemini", "buckets": [{"left": True, "label": "A"}]}]},
        {"pools": "abc"}, "abc", 5, {}, [],
        {"stale": "yes", "pools": [5, {"id": "claude", "buckets": [5, {"left": 5}]}]},
    ]
    net_disk_pool = [
        (None, None), ({"bytes_recv": 1000000, "bytes_sent": 500000},
                       {"read_bytes": 2000000, "write_bytes": 1000000}),
        ({"bytes_recv": 1500000, "bytes_sent": 400000},
         {"read_bytes": 500000, "write_bytes": 2000000}),
        ({"bytes_recv": 0, "bytes_sent": 0}, {"read_bytes": 0, "write_bytes": 0}),
        ({"bytes_recv": "x", "bytes_sent": 1}, {"read_bytes": "x", "write_bytes": 1}),
        ({"bytes_recv": 100}, {"read_bytes": 100}),
        (5, 5), ("x", "y"),
    ]
    vm_pool = [
        None, {"total": 32 * 1024**3, "available": 20 * 1024**3, "percent": 40.0},
        {"total": 16 * 1024**3, "available": 8 * 1024**3, "percent": 50},
        {"total": 0, "available": 0, "percent": 0},
        {"total": "32", "available": 1, "percent": 40},
        {"total": 32 * 1024**3},
        {"percent": 40},
    ]
    ssd_df_pool = [
        None, [], [{"name": "SSD A", "temp": 40.0}],
        [{"name": "SSD A", "temp": 40.0}, {"name": "SSD B", "temp": 45.0}],
        [{"name": None, "temp": None}, {"name": "SSD C", "temp": "42"}],
        [5, "x", {"name": "SSD D", "temp": 38.0}],
        [{"name": "N" * 40, "temp": 39.0}],
        [{"name": "SSD E", "temp": None}], "abc", 5,
        "__ERR__",
    ]
    df_gpu_pool = [
        None, {}, {"temp": 50, "use": 30, "pw": 120, "clk": 2800, "mclk": 10500,
                   "mu": 40, "fan": 1200},
        {"temp": None, "use": None, "pw": None, "clk": None, "mclk": None,
         "mu": None, "fan": None},
        {"temp": "50", "use": True}, 5, "abc", [],
    ]
    for i in range(64):
        hub = copy.deepcopy(df_hub_pool[i % len(df_hub_pool)])
        if i % 17 == 0:
            hub = None
        net, disk = net_disk_pool[i % len(net_disk_pool)]
        st = {
            "prev_net": [1699999999.0, {"bytes_recv": 900000, "bytes_sent": 400000}]
            if i % 3 == 0 else None,
            "prev_disk": [1699999999.0, {"read_bytes": 1000000, "write_bytes": 900000}]
            if i % 4 == 0 else None,
            "applied": copy.deepcopy(applied_cs),
        }
        raw = {
            "hub": copy.deepcopy(hub),
            "gpu_sample": copy.deepcopy(df_gpu_pool[i % len(df_gpu_pool)]),
            "cpu_temp": [None, 45.0, "45", True][i % 4],
            "cpu_clock": [None, 4500, "4500"][i % 3],
            "fan_snap": copy.deepcopy(fan_snap_df[i % len(fan_snap_df)]),
            "ssd_drives": copy.deepcopy(ssd_df_pool[i % len(ssd_df_pool)]),
            "has_psutil": i % 5 != 1,
            "vm": copy.deepcopy(vm_pool[i % len(vm_pool)]),
            "net": copy.deepcopy(net),
            "disk": copy.deepcopy(disk),
            "quota_block": copy.deepcopy(quota_pool[i % len(quota_pool)]),
            "cfg": {"turzx": {"quota_state": ["", "auto", None, "override"][i % 4]}}
            if i % 7 != 0 else None,
        }
        df_cases.append([st, raw, 1700000000.0 + (i % 6) * 1.5])
    ensure(rng, df_cases, 72, lambda r: [
        {"prev_net": r.choice([None, [r.uniform(1699999900, 1700000000),
                                      {"bytes_recv": r.randint(0, 2000000),
                                       "bytes_sent": r.randint(0, 1000000)}]]),
         "prev_disk": r.choice([None, [r.uniform(1699999900, 1700000000),
                                       {"read_bytes": r.randint(0, 2000000),
                                        "write_bytes": r.randint(0, 1000000)}]]),
         "applied": copy.deepcopy(applied_cs)},
        {"hub": copy.deepcopy(r.choice(df_hub_pool[:30])),
         "gpu_sample": copy.deepcopy(r.choice(df_gpu_pool)),
         "cpu_temp": r.choice([None, r.uniform(20, 80)]),
         "cpu_clock": r.choice([None, r.uniform(1000, 5000)]),
         "fan_snap": copy.deepcopy(r.choice(fan_snap_df)),
         "ssd_drives": copy.deepcopy(r.choice(ssd_df_pool)),
         "has_psutil": r.choice([True, False]),
         "vm": copy.deepcopy(r.choice(vm_pool)),
         "net": copy.deepcopy(r.choice([net_disk_pool[0][0], net_disk_pool[1][0]])),
         "disk": copy.deepcopy(r.choice([net_disk_pool[0][1], net_disk_pool[1][1]])),
         "quota_block": copy.deepcopy(r.choice(quota_pool)),
         "cfg": r.choice([None, {}, {"turzx": {"quota_state": "auto"}}])},
        r.choice([1700000000.0, 1700000001.5, 1700000005.0])])
    run(rec, H + "DataFeed.build", df_cases, _call_datafeed_build, mutating=True)

    # ---- get_telemetry
    gt_cases = []
    for i in range(56):
        gs = copy.deepcopy(gpu_smp_pool[i % len(gpu_smp_pool)])
        st = {
            "gpu_sample": gs,
            "cpu_temp": [None, 45.0, "45", NAN, True][i % 5],
            "ram_temp": [None, 38.0, "38"][i % 3],
            "cpu_clock": [None, 4500, "4500", 4500.6][i % 4],
            "cpu_clock_ts": [0.0, 1699999990.0, 1700000000.0][i % 3],
            "cpu_power": [None, 65.0, "65", 65.6][i % 4],
            "cpu_power_ts": [0.0, 1699999990.0, 1700000000.0][i % 3],
            "mb_rows": copy.deepcopy([[], [{"key": "a"}], ["a"], None, 5][i % 5]),
            "fan_snap": copy.deepcopy(fan_snap_pool[i % len(fan_snap_pool)]),
            "fan_temps": copy.deepcopy([{}, {"cpu": 45.0}, None, 5, []][i % 5]),
            "fan_targets": copy.deepcopy([{}, {"cpu": 50}, None, 5][i % 4]),
            "live_running": [True, False, 1, 0, None][i % 5],
            "gpu_feed_running": [True, False, 1, 0][i % 4],
            "vga_lcd_on": [True, False, 1, 0, None][i % 5],
            "mb_temp_led_running": [True, False, 1, 0][i % 4],
            "vga_temp_led_running": [True, False, 1, 0][i % 4],
            "mb_temp_sample": copy.deepcopy([None, 45.0, "x", {"cpu": 1}][i % 4]),
            "vga_temp_sample": copy.deepcopy([None, 50.0, "x", []][i % 4]),
            "upload_progress": copy.deepcopy([{}, {"pct": 0.5}, None, 5][i % 4]),
            "applied": copy.deepcopy(applied_variants[i % len(applied_variants)]),
            "cfg": copy.deepcopy(cfg_pool[i % len(cfg_pool)]),
            "turzx_info": copy.deepcopy(turzx_pool[i % len(turzx_pool)]),
            "lcd_open": [True, False][i % 2],
            "aura_open": [False, True][i % 2],
            "fan_open": [True, False][i % 2],
            "sys_theme": ["dark", "light", None, 5][i % 4],
            "ssd_tel": copy.deepcopy([{}, {"drives": []}, None][i % 3]),
            "ram_tel": copy.deepcopy([{}, {"total": 32}, None][i % 3]),
            "turzx": copy.deepcopy(turzx_tel_pool[i % len(turzx_tel_pool)])
            if (turzx_tel_pool := [{"ok": True}, None, 5]) else None,
            "leak_snap": copy.deepcopy(snap_pool[i % len(snap_pool)]),
            "water_hist": copy.deepcopy(hist_pool[i % len(hist_pool)]),
            "water_alarm": copy.deepcopy(alarm_pool[i % len(alarm_pool)]),
            "d5_snap": None,
            "aqua_tel": copy.deepcopy([{}, {"d5": {}}, None][i % 3]),
            "update": copy.deepcopy([{}, {"state": "idle"}, None][i % 3]),
            "logs": [],
        }
        if i % 11 == 0:
            st["turzx"] = copy.deepcopy(turzx_pool[i % len(turzx_pool)]) if isinstance(
                turzx_pool[i % len(turzx_pool)], dict) else {}
        if i % 2 == 0:
            st.update({
                "gpu_sample": {"temp": 50.0, "clk": 2800.0, "pw": 120.0, "use": 30.0,
                               "mu": 40.0, "fan": 1200.0, "mclk": 10500.0},
                "cpu_temp": 45.0, "ram_temp": 38.0,
                "cpu_clock": 4500.0, "cpu_clock_ts": 1700000000.0,
                "cpu_power": 65.0, "cpu_power_ts": 1700000000.0,
                "mb_rows": [], "fan_snap": [{"rpm": 1200}],
                "fan_temps": {}, "fan_targets": {},
                "live_running": False, "gpu_feed_running": False, "vga_lcd_on": False,
                "mb_temp_led_running": False, "vga_temp_led_running": False,
                "mb_temp_sample": None, "vga_temp_sample": None,
                "upload_progress": {},
                "applied": copy.deepcopy(applied_cs),
                "cfg": {"mode": 4, "brightness": 80},
                "turzx_info": {"connected": True, "mode": "stream", "error": ""},
                "lcd_open": True, "aura_open": True, "fan_open": True,
                "sys_theme": "dark", "ssd_tel": {}, "ram_tel": {},
                "turzx": {"ok": True},
                "leak_snap": {"connected": True, "pressure_mbar": 120.0},
                "water_hist": [[1700000000.0, 30.0]], "water_alarm": None,
                "aqua_tel": {}, "update": {},
            })
        gt_cases.append([st, 1700000000.0 + (i % 5) * 2.0])
    ensure(rng, gt_cases, 64, lambda r: [
        {
            "gpu_sample": copy.deepcopy(r.choice(gpu_smp_pool)),
            "cpu_temp": r.choice([None, r.uniform(20, 80)]),
            "ram_temp": r.choice([None, r.uniform(20, 80)]),
            "cpu_clock": r.choice([None, r.uniform(1000, 5000)]),
            "cpu_clock_ts": r.choice([0.0, r.uniform(1699999900, 1700000000)]),
            "cpu_power": r.choice([None, r.uniform(10, 200)]),
            "cpu_power_ts": r.choice([0.0, r.uniform(1699999900, 1700000000)]),
            "mb_rows": copy.deepcopy(r.choice([[], [{"key": "a"}], None, 5])),
            "fan_snap": copy.deepcopy(r.choice(fan_snap_pool)),
            "fan_temps": copy.deepcopy(r.choice([{}, {"cpu": 45.0}, None, 5])),
            "fan_targets": copy.deepcopy(r.choice([{}, {"cpu": 50}, None])),
            "live_running": r.choice([True, False]),
            "gpu_feed_running": r.choice([True, False]),
            "vga_lcd_on": r.choice([True, False]),
            "mb_temp_led_running": r.choice([True, False]),
            "vga_temp_led_running": r.choice([True, False]),
            "mb_temp_sample": r.choice([None, 45.0, "x"]),
            "vga_temp_sample": r.choice([None, 50.0, "x"]),
            "upload_progress": copy.deepcopy(r.choice([{}, {"pct": 0.5}, None])),
            "applied": copy.deepcopy(applied_cs),
            "cfg": copy.deepcopy(r.choice(cfg_pool[:12])),
            "turzx_info": copy.deepcopy(r.choice(turzx_pool[:12])),
            "lcd_open": r.choice([True, False]),
            "aura_open": r.choice([True, False]),
            "fan_open": r.choice([True, False]),
            "sys_theme": r.choice(["dark", "light"]),
            "ssd_tel": copy.deepcopy(r.choice([{}, None])),
            "ram_tel": copy.deepcopy(r.choice([{}, None])),
            "turzx": copy.deepcopy(r.choice([{"ok": True}, {}])),
            "leak_snap": copy.deepcopy(r.choice(snap_pool)),
            "water_hist": copy.deepcopy(r.choice(hist_pool[:12])),
            "water_alarm": copy.deepcopy(r.choice(alarm_pool)),
            "d5_snap": None,
            "aqua_tel": copy.deepcopy(r.choice([{}, None])),
            "update": copy.deepcopy(r.choice([{}, {"state": "idle"}, None])),
            "logs": [],
        },
        r.choice([1700000000.0, 1700000005.0, 1700000020.0])])
    run(rec, H + "get_telemetry", gt_cases, _call_get_telemetry, mutating=True)

    # ---- chuoi nhieu lan doc noi tiep (nguon mat/co lai, cache qua han)
    st = {
        "applied": _filled_applied(),
        "hub_data": {VVATER: [30.0, "°C"]},
        "water_hist": [], "water_alarm": None,
        "leak_snap": {"pressure_mbar": 120.0}, "d5_snap": None, "logs": [],
    }
    run_seq(rec, H + "_update_water", st, [
        ({VVATER: [30.0, "°C"]}, 1700000000.0),
        ({}, 1700000000.5),
        ({VVATER: [31.0, "°C"]}, 1700000001.0),
        ({VVATER: [45.0, "°C"]}, 1700000002.0),
        ({VVATER: [30.0, "°C"]}, 1700000003.0),
        ({VVATER: [None, "°C"]}, 1700000004.0),
        ({VVATER: [30.0, "°C"]}, 1700000604.0),
        ({VVATER: [46.0, "°C"]}, 1700000605.0),
    ], _call_update_water)

    st = {
        "applied": _filled_applied(),
        "water_hist": [], "water_alarm": None,
        "hub_data": {VCPU: [45.0, "°C"], VRAM: [38.0, "°C"], VVATER: [30.0, "°C"]},
        "cpu_temp": None, "ram_temp": None, "temp_ts": 0.0,
        "gpu_sample": {"temp": 50.0},
        "ssd": {"storage_ts": 1700000000.0, "storage": [{"temp": 40.0}, {"temp": 44.0}]},
        "leak_snap": {"pressure_mbar": 120.0}, "d5_snap": None, "logs": [],
    }
    run_seq(rec, H + "_read_fan_temps", st, [
        (1700000000.0,),
        (1700000001.0,),
        (1700000018.0,),
        (1700000025.0,),
    ], _call_read_fan_temps)
    st["hub_data"] = {VCPU: [46.0, "°C"], VRAM: [39.0, "°C"], VVATER: [45.0, "°C"]}
    run_seq(rec, H + "_read_fan_temps", st, [
        (1700000026.0,),
    ], _call_read_fan_temps)
    st["hub_data"] = None
    run_seq(rec, H + "_read_fan_temps", st, [
        (1700000100.0,),
    ], _call_read_fan_temps)
    st["hub_data"] = {VCPU: [44.0, "°C"], VVATER: [32.0, "°C"]}
    run_seq(rec, H + "_read_fan_temps", st, [
        (1700000200.0,),
    ], _call_read_fan_temps)

    st = {
        "applied": _filled_applied(),
        "water_hist": [[1700000000.0, 30.0]],
        "gpu_sample": {"temp": 55.0},
        "hub_data": {VCPU: [50.0, "°C"]},
        "cpu_temp": None, "ram_temp": None, "temp_ts": 0.0,
        "leak_snap": None, "d5_snap": None,
    }
    run_seq(rec, H + "_read_led_temp", st, [
        ("cpu", 1700000000.0),
        ("cpu", 1700000001.0),
        ("cpu", 1700000016.0),
        ("gpu", 1700000017.0),
        ("max", 1700000020.0),
        ("max", 1700000021.0),
        ("water", 1700000009.0),
        ("water", 1700000010.1),
    ], _call_read_led_temp)
    st["hub_data"] = {}
    run_seq(rec, H + "_read_led_temp", st, [
        ("cpu", 1700000022.0),
        ("max", 1700000022.5),
    ], _call_read_led_temp)

    st = {"cpu_clock": None, "cpu_clock_ts": 0.0}
    run_seq(rec, H + "_absorb_clock", st, [
        ({"[Tự đọc] CPU / Clock": [4500, "MHz"]}, 1700000000.0),
        ({"[Tự đọc] CPU / Clock": [50, "MHz"]}, 1700000001.0),
        ({"[HWiNFO] CPU / Core Clocks (avg)": [4600, "MHz"]}, 1700000002.0),
        ({}, 1700000003.0),
        ({"CPU / Clock": [None, "MHz"]}, 1700000004.0),
        ({"[Cơ bản] CPU / Clock": ["4700", "MHz"]}, 1700000005.0),
    ], _call_absorb_clock)
    st = {"cpu_power": None, "cpu_power_ts": 0.0}
    run_seq(rec, H + "_absorb_power", st, [
        ({"[Tự đọc] CPU / Package Power": [65.0, "W"]}, 1700000000.0),
        ({"[Tự đọc] CPU / Package Power": [0.0, "W"]}, 1700000001.0),
        ({"[HWiNFO] CPU / CPU Package Power": [2000.0, "W"]}, 1700000002.0),
        ({"[HWiNFO] CPU / CPU Package Power": ["70", "W"]}, 1700000003.0),
        ({"[HWiNFO] CPU / CPU Package Power": [NAN, "W"]}, 1700000004.0),
        ({"[HWiNFO] CPU / CPU Package Power": [80.0, "W"]}, 1700000005.0),
    ], _call_absorb_power)


# ============================================================ MAIN ==========

def main(argv=None):
    ap = argparse.ArgumentParser(description="Ghi mau parity hub/sysinfo")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args(argv)
    rng = random.Random(args.seed)
    rec = Rec()
    add_sysinfo(rec, rng)
    add_hwinfo(rec, rng)
    add_fps(rec, rng)
    add_history(rec, rng)
    add_hub(rec, rng)
    lines = [json.dumps(o, ensure_ascii=False, separators=(",", ":")) for o in rec.lines]
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        for ln in lines:
            f.write(ln + "\n")
    counts = {}
    for o in rec.lines:
        counts[o["fn"]] = counts.get(o["fn"], 0) + 1
    print(f"{len(rec.lines)} dong, {len(counts)} ham")
    for fn in sorted(counts):
        print(f"  {fn}: {counts[fn]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
