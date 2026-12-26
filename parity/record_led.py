#!/usr/bin/env python3
"""Ghi mau hanh vi Python cho parity_led: LED main (aura_mb), LED RAM (ene_dram),
quat (fan_mb), nuoc (water_cfg + temp_led).

Cach goi: python3 parity/record_led.py --seed N --out parity/led.jsonl
Moi dong: {"fn": "<module>.<ham>", "args": [...], "out": ...} (hoac "err": "TenLoi").
Ham sua tham so tai cho co them "args_after". Bytes ghi {"$b": hex}, so thuc dac
biet ghi {"$f": "nan"|"inf"|"-inf"|"-0.0"}.

Cac ham dung goi tin HID / thanh ghi duoc lay mau bang thiet bi gia:
- AuraMainboard voi h.write ghi lai tung goi 65 byte; args[0] la mo ta thiet bi
  {"fw", "n_argb", "mb_leds", "effect_base"}.
- EneDram voi bus gia ghi lai (dia chi, thanh ghi 16 bit, gia tri).
- FanRunner._run chay 1 vong voi dong ho gia, thiet bi gia.
"""

import argparse
import copy
import json
import math
import os
import random
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import aura_mb  # noqa: E402
import ene_dram  # noqa: E402
import fan_mb  # noqa: E402
import temp_led  # noqa: E402
import water_cfg  # noqa: E402

NAN = float("nan")
INF = float("inf")
NINF = float("-inf")
NZERO = -0.0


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


# ============================================================ AURA ==========

class FakeHid:
    def __init__(self):
        self.writes = []

    def write(self, buf):
        self.writes.append(bytes(buf))
        return len(buf)

    def close(self):
        pass


def aura_dev(fw="AUMA0-E6K5", n_argb=4, mb_leds=6, effect_base=None):
    return {"fw": fw, "n_argb": n_argb, "mb_leds": mb_leds, "effect_base": effect_base}


def _aura_from_dev(dev):
    a = aura_mb.AuraMainboard(log=lambda *_: None)
    a.h = FakeHid()
    a.fw = dev["fw"]
    table = bytearray(64)
    table[0x02] = int(dev["n_argb"]) & 0xFF
    table[0x1B] = int(dev["mb_leds"]) & 0xFF
    a.table = bytes(table)
    a.effect_base = dev["effect_base"]
    a.open = lambda: None
    return a


AURA_DEVS = [
    aura_dev("AUMA0-E6K5", 4, 6, None),
    aura_dev("AUMA0-E6K5", 4, 0, None),
    aura_dev("AUMA0-E6K5", 0, 0, None),
    aura_dev("AUMA0-E6K5", 2, 19, None),
    aura_dev("AUMA0-E6K5", 2, 20, None),
    aura_dev("AUMA0-E6K5", 1, 12, 0),
    aura_dev("AUMA0-E6K5", 1, 12, 3),
    aura_dev("AULA3-AR36", 4, 6, None),
    aura_dev("AULA3-AR36", 4, 6, 0),
    aura_dev("AULA3-AR36", 4, 6, 2),
    aura_dev("AULA3-AR36", 0, 6, 5),
    aura_dev("AULA3-X", 1, 2, None),
    aura_dev("", 0, 0, None),
    aura_dev("", 4, 6, None),
]


def _gen_mb_config():
    m = aura_mb.default_cfg()
    return m


def mb_configs():
    out = [_gen_mb_config()]
    modes = ["Static", "Breathing", "Flash", "Color Cycle", "Rainbow", "Wave",
             "Chase", "Chase Fade", "Nhấp nháy", aura_mb.TEMP_MODE,
             aura_mb.PRISM_MODE, "off", "Off", "OFF", "Tắt", "TAT", "Bogus", "", None]
    for sync in (False, True):
        for mode in modes:
            m = _gen_mb_config()
            m["sync"] = sync
            if sync:
                m["all"]["mode"] = mode
                m["all"]["color"] = "#12abef"
                m["all"]["brightness"] = 60
            else:
                for p in m["ports"].values():
                    p["mode"] = mode
                    p["color"] = "#12abef"
                    p["brightness"] = 60
            out.append(m)
    for bits in range(1, 8):
        m = _gen_mb_config()
        for i, p in enumerate(m["ports"].values()):
            p["mode"] = [aura_mb.TEMP_MODE, aura_mb.PRISM_MODE, "Static", "Wave"][i]
            p["off"] = bool(bits & (1 << i))
        out.append(m)
    for ch in (0, 1, 3, "2", " 3 ", 2.9, None, "abc", True, False, [], {}):
        m = _gen_mb_config()
        m["sync"] = False
        m["ports"]["g1"]["ch"] = ch
        m["sel"] = "g1"
        out.append(m)
    for leds in (0, 1, 6, -1, 60, 3.9, "5", None, "abc", True, False, [], {}):
        m = _gen_mb_config()
        m["sync"] = False
        m["ports"]["g1"]["leds"] = leds
        out.append(m)
    for off in (False, True, 0, 1, "0", "x", None, [], [1], {}, ""):
        m = _gen_mb_config()
        m["sync"] = True
        m["ports"]["g1"]["off"] = off
        out.append(m)
    for ch in (0, 1, 2, 3, 4, 5):
        m = _gen_mb_config()
        m["sync"] = True
        m["sel"] = "g%d" % ((ch % 4) + 1)
        m["ports"]["g%d" % ((ch % 4) + 1)]["ch"] = ch
        out.append(m)
    # thieu / sai kieu
    out.extend([
        {}, {"ports": {}}, {"ports": None}, {"ports": {"g1": None}},
        {"ports": {"g1": 5}}, {"ports": {"g1": {}}, "all": {}},
        {"ports": {"g1": {"mode": "Static"}}, "all": {"mode": "static"}, "sync": True},
        {"ports": {"g1": {"mode": "Static"}}, "all": None, "sync": True},
        {"ports": None, "all": None, "sync": False},
        None, 5, "abc", [], [1, 2], True,
    ])
    return out


def add_aura(rec, rng):
    A = "aura."

    # led_temp_defaults
    src_pool = [None, "", " ", "cpu", "CPU", " cpu ", "gpu", "GPU", "max", "water", "Water",
                "water ", "bogus", "đỏ", "Cpu\n", "c\u00a0pu", 0, 1, True, False, 5,
                2.5, [], ["cpu"], {}, {"a": 1}, NAN, INF, NINF, -0.0, 10 ** 18, "max\t",
                "water\n", "GPU ", "\tgpu", "MAX", "MaX", "cpu", "gpu", "max", "water",
                "water", "cpu ", "x", "Cpu", "đỏ ", 1.5, "0", "None"]
    run(rec, A + "led_temp_defaults", [(x,) for x in src_pool],
        lambda source: aura_mb.led_temp_defaults(source))
    ensure(rng, [], 0, lambda r: None)
    run(rec, A + "led_presets", [()], lambda: aura_mb.led_presets())

    # fresh_water_temp
    hist_pool = [
        None, [], [[1000.0, 30.0]], [[1000.0, 30.0], [1001.0, 31.5]],
        [[1000.0, 20.0], [1000.5, 21.0], [1001.0, 29.9]],
        [[0, 20]], [[990, 20], [1000, 25]], [[-100, 30], [1000, 30]],
        [[1000, None]], [[1000, "abc"]], [[1000, "30.5"]], [[1000, 3]],
        [[1000, NAN]], [[1000, INF]], [[1000, NINF]], [[NAN, 30]],
        [[INF, 30]], [[-INF, 30]], [["abc", 30]], [[None, 30]],
        [[1000]], [[1000, 30, 40]], [{"a": 1}], [], "abc", 5, {"k": [1000, 30]},
        [True, 30], [[True, 30]], [[1000, True]], [[1000, 30.0], None],
        [[1000, 30.0], [1001]], [[1000, 30.0], {"0": 5}],
    ]
    now_pool = [1000.0, 1000.5, 1010.0, 1010.1, 995.0, 0, -5, "1000", " 1000.5 ", "abc", "", NAN,
                INF, NINF, -0.0, True, False, [1000], None, 10 ** 18]
    max_pool = [10.0, 10, 0, -1, 1e9, "10", "abc", "", None, NAN, INF, NINF, -0.0, True, False, [10]]
    fw_cases = []
    for i in range(46):
        hist = hist_pool[i % len(hist_pool)]
        now = now_pool[i % len(now_pool)]
        if now is None:
            now = 1000.0
        ma = max_pool[i % len(max_pool)]
        fw_cases.append([hist, now, ma])
    fw_cases.extend([
        [[[1000, 30]], 1010.0, 10], [[[1000, 30]], 1010.0001, 10],
        [[[1000, 30]], 1010.1, 10], [[[1000, 30]], 1010.0, 10],
        [[[1000, NAN]], "x", "abc"], [[[1000, INF]], "x", "abc"],
    ])
    ensure(rng, fw_cases, 52, lambda r: [
        [[1000.0 + r.uniform(-20, 20), r.uniform(-10, 100)]],
        r.choice([1000, 1005, 1020, "1000", NAN]),
        r.choice([10.0, 5, "10", NAN])])
    run(rec, A + "fresh_water_temp", fw_cases,
        lambda hist, now, max_age: aura_mb.fresh_water_temp(hist, now=now, max_age=max_age))

    # _lerp_rgb
    rgb_a = [
        (0, 0, 0), (255, 255, 255), (255, 0, 0), (0, 255, 0), (0, 0, 255),
        (10, 20, 30), (1, 2, 3), (254, 128, 1), (0, 0), (0, 0, 0, 0),
        [1.5, 2.5, 3.5], [-5, 300, 10], [NAN, 0, 0], [INF, 0, 0], [10 ** 18, 0, 0],
        "abc", "123", 5, None, [], {}, True, [True, False, True], {"0": 1, "1": 2, "2": 3},
        [-0.0, 0.0, -0.0], [0.5, 0.5, 0.5], [1e300, 0, 0],
    ]
    ks = [0, 1, 0.5, -0.5, 2, 0.25, 1.0 / 3.0, 0.1, 0.9, NAN, INF, NINF, -0.0,
          True, False, "0.5", "abc", "", None, 10 ** 18, [0.5], {}]
    lerp_cases = []
    for i in range(46):
        a = rgb_a[i % len(rgb_a)]
        b = rgb_a[(i * 7 + 3) % len(rgb_a)]
        k = ks[i % len(ks)]
        lerp_cases.append([a, b, k])
    lerp_cases.extend([[None, (0, 0, 0), 0.5], [(0, 0, 0), None, 0.5], [5, 5, 5]])
    ensure(rng, lerp_cases, 52, lambda r: [
        [r.randint(-10, 300), r.randint(-10, 300), r.randint(-10, 300)],
        [r.randint(-10, 300), r.randint(-10, 300), r.randint(-10, 300)],
        r.choice([r.uniform(-2, 2), 0, 1, NAN, -0.0, True, "0.5"])])
    run(rec, A + "_lerp_rgb", lerp_cases,
        lambda a, b, k: aura_mb._lerp_rgb(a, b, k))

    # _rgb_list
    colors_pool = [
        None, [], ["#ff0000"], ["#00ff00", "#0000ff"], ["#ff0000", "#00ff00", "#0000ff"],
        ["#ff0000", "#00ff00", "#0000ff", "#ffffff"],
        [[1, 2, 3]], [[1, 2, 3], [4, 5, 6], [7, 8, 9]],
        [(10, 20, 30), (40, 50, 60)], ["#abc", [1, 2, 3]],
        ["#gggggg"], ["", "đỏ", 5], [5, "abc"], [None, None, None],
        [[-5, 300, 20]], [[NAN, 0, 0]], [[INF, 0, 0]], [True, False, True],
        "abcdef", "abc", 5, {"a": 1}, {"0": 1, "1": 2, "2": 3},
        [{"a": 1}, [1, 2, 3]], [[1, 2], [3, 4]], [[1, 2, 3, 4, 5]], [[], [], []],
        ["#fff", None, "#000"], [None], ["#123456"], ["#1234"],
    ]
    def_pool = [aura_mb.PRISM_COLORS, None, [], ["#000000"], "abc", 5, [1, 2, 3]]
    rl_cases = []
    for i in range(46):
        rl_cases.append([colors_pool[i % len(colors_pool)], def_pool[i % len(def_pool)]])
    rl_cases.extend([[None, None], [None, "abc"], [5, None], ["abc", None]])
    ensure(rng, rl_cases, 52, lambda r: [
        r.choice([None, [], ["#ff0000"], [[r.randint(-5, 300) for _ in range(3)]],
                  [r.choice(["#fff", "#123456", "#abc", "đỏ", 5])]]),
        r.choice([None, [], ["#000000"], "abc", r.choice(list(aura_mb.PRISM_COLORS))])])
    run(rec, A + "_rgb_list", rl_cases,
        lambda colors, default: aura_mb._rgb_list(colors, default))

    # prism_color
    u_pool = [0, 1, 0.5, 0.25, 0.75, -0.25, -1, 2.3, 1.0 / 3.0, NAN, INF, NINF, -0.0,
              True, False, "0.5", "abc", "", None, 10 ** 18, [0.5], {}, 0.999999, 1e-9]
    pc_cases = []
    colors_arg_pool = colors_pool + [None, ["#ff0000", "#00ff00", "#0000ff"], "abc"]
    for i in range(46):
        pc_cases.append([u_pool[i % len(u_pool)], colors_arg_pool[i % len(colors_arg_pool)]])
    ensure(rng, pc_cases, 52, lambda r: [
        r.choice([r.uniform(-3, 3), r.randint(-5, 5), NAN, INF, -0.0, "0.5", True]),
        r.choice([None, ["#ff0000", "#00ff00", "#0000ff"], [[1, 2, 3], [4, 5, 6]],
                  "abc", ["#abc", "#def"]])])
    run(rec, A + "prism_color", pc_cases,
        lambda u, colors: aura_mb.prism_color(u, colors))

    # prism_frame
    phase_pool = [0, 1, 0.5, 0.25, -0.3, 2.7, NAN, INF, NINF, -0.0, True, "0.5", "abc", "", None]
    n_pool = [0, 1, 2, 3, 5, 12, -1, 2.9, "3", "abc", None, True, False, NAN, INF, [], {}]
    br_pool = [100, 0, 50, -10, 150, 2.5, "50", "abc", None, NAN, INF, True, False, 10 ** 18]
    pf_cases = []
    for i in range(46):
        pf_cases.append([phase_pool[i % len(phase_pool)], n_pool[i % len(n_pool)],
                         colors_arg_pool[i % len(colors_arg_pool)], br_pool[i % len(br_pool)]])
    ensure(rng, pf_cases, 52, lambda r: [
        r.choice([r.uniform(-2, 2), NAN, INF, -0.0, "0.5"]),
        r.choice([1, 2, 3, 4, 6, 0, -1, "3"]),
        r.choice([None, ["#ff0000", "#00ff00", "#0000ff"], [[10, 20, 30]]]),
        r.choice([100, 0, 50, 33, -10, 150, "50", True])])
    run(rec, A + "prism_frame", pf_cases,
        lambda phase, n, colors, brightness: aura_mb.prism_frame(phase, n, colors, brightness))

    # hsv_to_rgb
    hv = [0, 1, 0.5, 0.25, 0.75, -0.25, -1, 2.3, 1.0 / 3.0, 0.999999, 1e-9, NAN, INF, NINF,
          -0.0, True, False, "0.5", "abc", "", None, 10 ** 18, [0.5], {}]
    sv = [1.0, 0.5, 0, -1, 2, NAN, INF, NINF, -0.0, True, False, "0.5", "abc", None, 1, 0.25, 10 ** 18]
    vv = [1.0, 0.5, 0, -1, 2, NAN, INF, NINF, -0.0, True, False, "0.5", "abc", None, 1, 0.75, 10 ** 18]
    hsv_cases = []
    for i in range(48):
        hsv_cases.append([hv[i % len(hv)], sv[(i * 3 + 1) % len(sv)], vv[(i * 5 + 2) % len(vv)]])
    hsv_cases.extend([[0, NAN, NAN], [NAN, 0, 0], [0.5, NAN, 0.5], [0.5, 0.5, NAN]])
    ensure(rng, hsv_cases, 54, lambda r: [
        r.choice([r.uniform(-2, 2), r.randint(-3, 3), NAN, -0.0, "0.5"]),
        r.choice([r.uniform(-0.5, 1.5), 0, 1, NAN, "0.5"]),
        r.choice([r.uniform(-0.5, 1.5), 0, 1, NAN, True])])
    run(rec, A + "hsv_to_rgb", hsv_cases,
        lambda h, s, v: aura_mb.hsv_to_rgb(h, s, v))

    # _anim_scale
    rgb_vals = [(0, 0, 0), (255, 255, 255), (255, 0, 0), (10, 20, 30), (1, 2, 3), (0, 0),
                (0, 0, 0, 0), [1.5, 2.5, 3.5], [-5, 300, 10], [NAN, 0, 0], [INF, 0, 0],
                "abc", "123", 5, None, [], {}, True, [True, False, True], [-0.0, 0, 0],
                [10 ** 18, 0, 0], [1e300, 0, 0], {"0": 1, "1": 2, "2": 3}]
    br_vals = [100, 0, 50, -10, 150, 2.5, "50", "abc", "", None, NAN, INF, NINF, -0.0,
               True, False, 10 ** 18, [50], {}]
    k_vals = [1.0, 0.5, 0, -1, 2, NAN, INF, NINF, -0.0, True, False, "0.5", "abc", None,
              [0.5], 10 ** 18, 0.25, 1.0 / 3.0]
    as_cases = []
    for i in range(46):
        as_cases.append([rgb_vals[i % len(rgb_vals)], br_vals[i % len(br_vals)],
                         k_vals[(i * 7 + 2) % len(k_vals)]])
    ensure(rng, as_cases, 52, lambda r: [
        r.choice([(r.randint(-5, 300), r.randint(-5, 300), r.randint(-5, 300)),
                  [r.uniform(-5, 300) for _ in range(3)], "abc", 5]),
        r.choice([100, 0, 50, r.uniform(-20, 140), "50", NAN, True]),
        r.choice([1.0, 0.5, 0, r.uniform(-1, 2), NAN, "0.5", True])])
    run(rec, A + "_anim_scale", as_cases,
        lambda rgb, brightness, k: aura_mb._anim_scale(rgb, brightness, k))

    # is_dynamic_mode
    modes_pool = ["Static", "Breathing", "Flash", "Color Cycle", "Rainbow", "Wave", "Chase",
                  "Chase Fade", "Nhấp nháy", aura_mb.TEMP_MODE, aura_mb.PRISM_MODE, "off", "Off",
                  "OFF", "Tắt", "TAT", "breathing", "STATIC", "Đổi màu", "đỏ", "", " ",
                  " Static", "Static ", "Rainbow\n", None, 0, 1, 5, True, False, 2.5, [],
                  ["Breathing"], {}, {"a": 1}, NAN, INF, NINF, -0.0, 10 ** 18]
    run(rec, A + "is_dynamic_mode", [(m,) for m in modes_pool],
        lambda mode: aura_mb.is_dynamic_mode(mode))
    ensure(rng, [], 0, lambda r: None)

    # anim_frame
    anim_modes = ["Static", "Breathing", "Flash", "Color Cycle", "Rainbow", "Wave", "Chase",
                  "Chase Fade", "Nhấp nháy", "off", "Off", "OFF", "Tắt", "TAT", "Bogus", "",
                  None, 5, True, aura_mb.TEMP_MODE, aura_mb.PRISM_MODE, "Đổi màu"]
    t_pool = [0, 0.1, 0.25, 0.5, 1, 1.5, 2, 2.5, 3, 4, 6, 8, 10, -0.5, -1, 100.3, 0.333,
              1e-6, NAN, INF, NINF, -0.0, True, False, "0.5", "abc", "", None, 10 ** 18]
    color_pool = ["#ffffff", "#ff0000", "#00ff00", "#0000ff", "#12abef", "#abc", "fff",
                  "#gggggg", "", "đỏ", None, 0, 1, 5, True, [], {}, [1, 2, 3], "#12345678"]
    br_pool2 = [100, 0, 50, -10, 150, 2.5, "50", "abc", "", None, NAN, INF, True, False, 10 ** 18]
    n_small = [1, 2, 3, 4, 5, 6, 10, 0, -1, 2.9, "3", "abc", None, True, False, NAN, INF]
    anim_cases = []
    for i in range(60):
        anim_cases.append([anim_modes[i % len(anim_modes)], t_pool[i % len(t_pool)],
                           n_small[i % len(n_small)], color_pool[i % len(color_pool)],
                           br_pool2[i % len(br_pool2)]])
    # phu hop moi mode
    for mode in anim_modes[:22]:
        anim_cases.append([mode, 1.25, 4, "#12abef", 80])
    ensure(rng, anim_cases, 90, lambda r: [
        r.choice(anim_modes), r.choice([r.uniform(-2, 10), r.randint(0, 12), NAN, 2.5]),
        r.choice([1, 2, 3, 4, 5, 6]), r.choice(color_pool), r.choice(br_pool2)])
    run(rec, A + "anim_frame", anim_cases,
        lambda mode, t, n, color, brightness: aura_mb.anim_frame(mode, t, n, color, brightness))

    # is_aula3
    fw_pool = ["", "AULA3-", "AULA3-AR36", "aula3-AR36", "AULA3", "AUMA0-E6K5", "AUMA",
               " AULA3-AR36", "AULA3-AR36 ", "đỏ", None, 0, 1, 5, True, False, 2.5, [],
               ["AULA3-AR36"], {}, NAN, INF, 10 ** 18, "AULA3-AR36\x00", "AULA3-A", "AULA3",
               "AULA", "AU", "AUMA", "AUMA1", "auM", "AULA4-AR36", "AULA3-AR36A", "x",
               "đỏ", " ", "\tAULA3", "AULA3_AR36", "AULA3N", "AULA3-", "AULA3--", "AULA3-0"]
    run(rec, A + "is_aula3", [(f,) for f in fw_pool], lambda fw: aura_mb.is_aula3(fw))
    ensure(rng, [], 0, lambda r: None)

    # effect_of
    eo_ch = [0, 1, 2, 3, 4, 5, 6, 7, -1, 10, 1.5, True, False, "0", "1", "abc", "",
             None, NAN, INF, [0], {}, 10 ** 18, -10 ** 18]
    eo_fw = ["", "AULA3-", "AULA3-AR36", "AULA3-X", "AUMA0-E6K5", "aula3-AR36", " AULA3-AR36",
             None, 0, 1, 5, True, False, [], ["AULA3-AR36"], {}, "đỏ", NAN, INF, 10 ** 18]
    eo_leds = [1, 0, 2, 6, -1, True, False, "1", "abc", None, [1], {}, NAN, INF, 10 ** 18, 2.5]
    eo_cases = []
    for i in range(52):
        eo_cases.append([eo_ch[i % len(eo_ch)], eo_fw[(i * 3 + 1) % len(eo_fw)],
                         eo_leds[(i * 5 + 2) % len(eo_leds)]])
    ensure(rng, eo_cases, 58, lambda r: [
        r.choice([r.randint(-2, 10), r.choice([0, 1, 2, 3, 4, 5, 6, 7]),
                  r.choice(["0", "1", "abc", None, 1.5, True])]),
        r.choice(["AULA3-AR36", "AULA3-", "AUMA0-E6K5", "", None, 5, "đỏ"]),
        r.choice([0, 1, 2, 6, -1, "1", None, True])])
    run(rec, A + "effect_of", eo_cases,
        lambda ch, fw, mb_leds: aura_mb.effect_of(ch, fw, mb_leds))

    # default_cfg
    run(rec, A + "default_cfg", [()], lambda: aura_mb.default_cfg())

    # fill_cfg
    fill_cases = [
        [{}], [{"mb_led": {}}], [{"other": 1}], [{"mb_led": {"extra": 1}}],
        [{"mb_led": aura_mb.default_cfg()}],
        [{"mb_led": {"sync": True}}], [{"mb_led": {"sel": "g2"}}],
        [{"mb_led": {"sel": "g9"}}], [{"mb_led": {"sel": None}}],
        [{"mb_led": {"sel": 5}}], [{"mb_led": {"sel": True}}],
        [{"mb_led": {"all": {}}}], [{"mb_led": {"all": {"mode": "Wave"}}}],
        [{"mb_led": {"all": None}}], [{"mb_led": {"all": 5}}],
        [{"mb_led": {"ports": {}}}], [{"mb_led": {"ports": {"g1": {}}}}],
        [{"mb_led": {"ports": {"g1": {"mode": "Breathing"}}}}],
        [{"mb_led": {"ports": {"g5": {"mode": "Wave"}}}}],
        [{"mb_led": {"ports": None}}], [{"mb_led": {"ports": []}}],
        [{"mb_led": {"ports": {"g1": None}}}], [{"mb_led": {"ports": {"g1": 5}}}],
        [{"mb_led": {"temp": {}}}],
        [{"mb_led": {"temp": {"source": "gpu"}}}],
        [{"mb_led": {"temp": {"source": " GPU "}}}],
        [{"mb_led": {"temp": {"source": "bogus"}}}],
        [{"mb_led": {"temp": {"source": None}}}],
        [{"mb_led": {"temp": {"source": ""}}}],
        [{"mb_led": {"temp": {"source": 5}}}],
        [{"mb_led": {"temp": {"source": ["cpu"]}}}],
        [{"mb_led": {"temp": {"source": "đỏ"}}}],
        [{"mb_led": {"temp": {"source": "water", "alarm_flash": False}}}],
        [{"mb_led": {"temp": {"alarm_flash": 0}}}],
        [{"mb_led": {"temp": {"alarm_flash": 1}}}],
        [{"mb_led": {"temp": {"alarm_flash": "x"}}}],
        [{"mb_led": {"temp": {"alarm_flash": None}}}],
        [{"mb_led": {"temp": {"alarm_flash": []}}}],
        [{"mb_led": {"temp": None}}],
        [{"mb_led": {"temp": 5}}],
        [{"mb_led": None}], [{"mb_led": 5}], [{"mb_led": []}], [{"mb_led": "abc"}],
        [[]], [["mb_led"]], ["abc"], [None], [5], [True], [0],
        [{"mb_led": {"all": {"color": "#123456", "brightness": 20}, "sync": True}}],
    ]
    ensure(rng, fill_cases, 58, lambda r: [
        {"mb_led": {"sync": r.choice([True, False, 1, 0]),
                    "sel": r.choice(["g1", "g2", "g3", "g4", "g9", None]),
                    "ports": r.choice([{}, {"g1": {"mode": r.choice(["Static", "Wave", None])}},
                                        {"g2": {"off": r.choice([True, False, 1, 0])}}]),
                    "temp": r.choice([{}, {"source": r.choice(["cpu", "gpu", "water", "max", "x", None, 5])},
                                      {"alarm_flash": r.choice([True, False, 0, "x"])}])}}])
    run(rec, A + "fill_cfg", fill_cases, lambda cfg: aura_mb.fill_cfg(cfg), mutating=True)

    # hex2rgb
    h_pool = [None, "", "#", "##", "#fff", "fff", "#ffffff", "ffffff", "#FF00aa", "00ff00",
              "#12", "#1234", "#12345678", "##abc", "  #fff", "# fff", "####ff0000", "zzzzzz",
              "#ff00gg", "đỏ", "đỏđỏđỏ", "0", "1", "12", "1234", "abcd", "ABCDEF", "#abc",
              0, 1, True, False, 5, 255, 10 ** 18, 2.5, NAN, INF, NINF, -0.0, [], [1, 2, 3],
              {}, {"h": "#fff"}, "#000000", "#123456", "  ", "\t#fff\n", "#ffff", "fffff"]
    run(rec, A + "hex2rgb", [(h,) for h in h_pool], lambda h: aura_mb.hex2rgb(h))
    ensure(rng, [], 0, lambda r: None)

    # scale
    scale_rgb = [(0, 0, 0), (255, 255, 255), (255, 0, 0), (10, 20, 30), (1, 2, 3),
                 (0, 0), (0, 0, 0, 0), [1.5, 2.5, 3.5], [-5, 300, 10], [NAN, 0, 0],
                 [INF, 0, 0], "abc", "123", 5, None, [], {}, True, [True, False, True],
                 [10 ** 18, 0, 0], [-0.0, 0, 0], [1e300, 0, 0], {"0": 1, "1": 2, "2": 3}]
    scale_br = [100, 0, 50, -10, 150, 2.5, "50", "abc", "", None, NAN, INF, NINF, -0.0,
                True, False, 10 ** 18, [50], {}]
    sc_cases = []
    for i in range(48):
        sc_cases.append([scale_rgb[i % len(scale_rgb)], scale_br[i % len(scale_br)]])
    sc_cases.extend([[None, 50], [(1, 2, 3), None], [5, 50], ["abc", 50]])
    ensure(rng, sc_cases, 54, lambda r: [
        r.choice([(r.randint(-5, 300), r.randint(-5, 300), r.randint(-5, 300)),
                  [r.uniform(-5, 300) for _ in range(3)], "abc", 5]),
        r.choice([100, 0, 50, r.uniform(-20, 140), "50", NAN, True, 10 ** 18])])
    run(rec, A + "scale", sc_cases, lambda rgb, br: aura_mb.scale(rgb, br))

    # gradient
    grad_t = [0, 20, 28, 34, 40, 45, 50, 60, 80, 100, -10, 1000, 0.5, 2.5, NAN, INF, NINF,
              -0.0, True, False, "50", "abc", None, 10 ** 18]
    grad_cols = [
        ["#ff0000", "#00ff00", "#0000ff"], ["#00a0ff", "#00ff60", "#ff0030"],
        ["#3fb6e8", "#ff9a1f", "#ff0a2b"], ["#fff", "#000", "#f00"],
        ["#ff0000"], ["#ff0000", "#00ff00"], ["#ff0000", "#00ff00", "#0000ff", "#ffffff"],
        [], None, "abcdef", ["#ff0000", NAN, "#0000ff"], ["#ff0000", None, "#0000ff"],
        ["đỏ", "#00ff00", "#0000ff"], ["#gggggg", "#00ff00", "#0000ff"],
        [["#ff0000", "#00ff00", "#0000ff"]], 5,
    ]
    gr_cases = []
    for i in range(48):
        gr_cases.append([grad_t[i % len(grad_t)], grad_t[(i * 3 + 1) % len(grad_t)],
                         grad_t[(i * 5 + 2) % len(grad_t)], grad_cols[i % len(grad_cols)]])
    ensure(rng, gr_cases, 54, lambda r: [
        r.choice([r.uniform(-20, 120), r.randint(-10, 100), NAN, INF, -0.0]),
        r.choice([20, 30, 45, 0, 80, NAN]),
        r.choice([60, 80, 40, 100, 20, NAN]),
        r.choice([["#ff0000", "#00ff00", "#0000ff"], ["#3fb6e8", "#ff9a1f", "#ff0a2b"],
                  ["#fff", "#000"], ["#ff0000"]])])
    run(rec, A + "gradient", gr_cases,
        lambda t, lo, hi, colors: aura_mb.gradient(t, lo, hi, colors))

    # effective
    eff_cases = []
    mc = mb_configs()
    pids = ["g1", "g2", "g3", "g4", "g5", None, "G1", 0, 1]
    for i in range(56):
        eff_cases.append([mc[i % len(mc)], pids[i % len(pids)]])
    eff_cases.extend([
        [{"ports": {}, "all": {}}, "g1"],
        [{"ports": {"g1": {}}, "all": {"mode": "Static", "color": "#fff", "brightness": 50}}, "g1"],
        [{"ports": {"g1": {"ch": 0}}, "all": {}}, "g1"],
        [{"ports": {"g1": {"leds": 0}}, "all": {}}, "g1"],
        [{"ports": {"g1": {"ch": "abc"}}, "all": {}}, "g1"],
        [{"ports": {"g1": {"leds": "abc"}}, "all": {}}, "g1"],
        [{"ports": {"g1": {}}, "sync": None, "all": 5}, "g1"],
    ])
    ensure(rng, eff_cases, 66, lambda r: [
        {"ports": {"g1": {"mode": r.choice(["Static", "Wave", None, 5]),
                          "color": r.choice(["#fff", "#12abef", None, 5]),
                          "brightness": r.choice([100, 0, 50, "50", None]),
                          "off": r.choice([True, False, 0, 1, None]),
                          "ch": r.choice([0, 1, 3, "2", None]),
                          "leds": r.choice([0, 6, 60, "5", None])}},
         "all": {"mode": r.choice(["Static", "Wave", None]),
                 "color": r.choice(["#fff", None, 5]),
                 "brightness": r.choice([100, 0, 50, "50", None])},
         "sync": r.choice([True, False, 0, 1, None])},
        "g1"])
    run(rec, A + "effective", eff_cases, lambda m, pid: aura_mb.effective(m, pid))

    # ports helpers
    for fn_name, call in [
        ("temp_ports", lambda m: aura_mb.temp_ports(m)),
        ("prism_ports", lambda m: aura_mb.prism_ports(m)),
        ("sw_ports", lambda m: aura_mb.sw_ports(m)),
    ]:
        cases = [[m] for m in mc]
        run(rec, A + fn_name, cases, call)
    fw_vals = ["", "AUMA0-E6K5", "AULA3-AR36", "AULA3-", "aula3-ar36", None, 0, 5, True, "đỏ"]
    app_cases = []
    for i in range(len(mc)):
        app_cases.append([mc[i], fw_vals[i % len(fw_vals)]])
    app_cases.extend([[None, "AULA3-AR36"], [5, None], [{}, "AULA3-AR36"],
                      [{"ports": {}}, "AUMA0"], [[], "AULA3-AR36"]])
    run(rec, A + "app_ports", app_cases,
        lambda m, fw: aura_mb.app_ports(m, fw))
    run(rec, A + "needs_runner", app_cases,
        lambda m, fw: aura_mb.needs_runner(m, fw))

    # _darken_pairs
    darken_cases = []
    ids_pool = [[], ["g1"], ["g2"], ["g1", "g2"], ["g3"], ["g4"], ["g1", "g2", "g3", "g4"],
                ["g5"], ["g1", "g3"], 5, None, "g1", {"g1": 1}]
    for i in range(56):
        darken_cases.append([AURA_DEVS[i % 6], mc[i % len(mc)], ids_pool[i % len(ids_pool)]])

    def call_darken(dev, m, ids):
        a = _aura_from_dev(dev)
        r = aura_mb.MbTempRunner(a, lambda: m, lambda source: None, log=lambda *a, **k: None)
        r._darken_pairs(m, ids)
        return list(a.h.writes)

    def _shared_mb(ch=1):
        m = _gen_mb_config()
        m["sync"] = False
        for p in m["ports"].values():
            p["ch"] = ch
            p["mode"] = "Static"
            p["color"] = "#112233"
            p["brightness"] = 80
        return m

    m_sh = _shared_mb(1)
    darken_cases.extend([
        [AURA_DEVS[0], copy.deepcopy(m_sh), ["g1"]],
        [AURA_DEVS[0], copy.deepcopy(m_sh), ["g1", "g2"]],
        [AURA_DEVS[0], copy.deepcopy(m_sh), ["g1", "g2", "g3"]],
        [AURA_DEVS[0], copy.deepcopy(m_sh), ["g1", "g2", "g3", "g4"]],
        [AURA_DEVS[1], copy.deepcopy(m_sh), ["g1"]],
        [AURA_DEVS[6], copy.deepcopy(m_sh), ["g1"]],
        [AURA_DEVS[1], _gen_mb_config(), ["g1"]],
        [AURA_DEVS[7], _gen_mb_config(), ["g1"]],
        [AURA_DEVS[7], _gen_mb_config(), ["g2"]],
        [AURA_DEVS[7], _gen_mb_config(), ["g2", "g3"]],
        [AURA_DEVS[8], _gen_mb_config(), ["g1"]],
        [AURA_DEVS[9], _gen_mb_config(), ["g1"]],
    ])
    m_off = _shared_mb(1)
    m_off["ports"]["g2"]["off"] = True
    darken_cases.append([AURA_DEVS[0], m_off, ["g1"]])
    m_temp = _shared_mb(1)
    m_temp["ports"]["g2"]["mode"] = aura_mb.TEMP_MODE
    m_temp["temp"]["colors"] = ["#ff8800", "#00ff00", "#0000ff"]
    darken_cases.append([AURA_DEVS[0], m_temp, ["g1"]])
    m_prism = _shared_mb(1)
    m_prism["ports"]["g2"]["mode"] = aura_mb.PRISM_MODE
    darken_cases.append([AURA_DEVS[0], m_prism, ["g1"]])
    m_badb = _shared_mb(1)
    m_badb["ports"]["g2"]["mode"] = "Bogus"
    darken_cases.append([AURA_DEVS[0], m_badb, ["g1"]])
    m_par = _shared_mb(1)
    m_par["ports"]["g3"]["mode"] = aura_mb.TEMP_MODE
    m_par["temp"]["colors"] = []
    darken_cases.append([AURA_DEVS[0], m_par, ["g1"]])
    m_missing = _shared_mb(1)
    del m_missing["ports"]["g3"]
    darken_cases.append([AURA_DEVS[0], m_missing, ["g1"]])
    m_leds = _shared_mb(1)
    for p in m_leds["ports"].values():
        p["leds"] = 6
    m_leds["ports"]["g2"]["brightness"] = 0
    darken_cases.append([AURA_DEVS[0], m_leds, ["g1"]])
    darken_cases.append([AURA_DEVS[0], copy.deepcopy(m_sh), ["g9"]])
    darken_cases.append([AURA_DEVS[0], copy.deepcopy(m_sh), "g1"])
    ensure(rng, darken_cases, 62, lambda r: [
        r.choice(AURA_DEVS[:10]),
        r.choice([_gen_mb_config(), mc[r.randint(0, min(12, len(mc) - 1))]]),
        r.choice([[], ["g1"], ["g1", "g2"], ["g2", "g3"]])])
    run(rec, A + "_darken_pairs", darken_cases, call_darken)

    # HID builders
    def call_set_effect(dev, ch, mode, rgb):
        a = _aura_from_dev(dev)
        a.set_effect(ch, mode, rgb)
        return list(a.h.writes)

    se_ops = [(0, 1, [255, 0, 0]), (1, 2, [10, 20, 30]), (2, 0, [0, 0, 0]),
              (3, 255, [1, 2, 3]), (4, 1, [255, 255, 255]), (5, 13, [0, 255, 0]),
              (6, 2, [7, 8, 9]), (7, 1, [100, 110, 120]), (19, 4, [1, 2, 3]),
              (20, 1, [1, 2, 3]), (0, 2, [0, 0, 255]), (1, 4, [0, 0, 0])]
    se_cases = []
    for dev in AURA_DEVS:
        for op in se_ops[:3]:
            se_cases.append([dev, op[0], op[1], op[2]])
    for i in range(56 - len(se_cases)):
        se_cases.append([AURA_DEVS[i % len(AURA_DEVS)], se_ops[i % len(se_ops)][0],
                         se_ops[i % len(se_ops)][1], se_ops[i % len(se_ops)][2]])
    ensure(rng, se_cases, 64, lambda r: [
        r.choice(AURA_DEVS[:10]), r.choice([0, 1, 2, 3, 4, 5, 6, 7, 10]),
        r.choice([0, 1, 2, 4, 7, 9, 11, 13, 255]),
        [r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]])
    run(rec, A + "set_effect", se_cases, call_set_effect)

    def call_commit():
        a = _aura_from_dev(AURA_DEVS[0])
        a.commit()
        return list(a.h.writes)

    run(rec, A + "commit", [()], call_commit)

    def call_direct(dev, ch, colors):
        a = _aura_from_dev(dev)
        a.direct(ch, colors)
        return list(a.h.writes)

    color_lists = [
        [], [[255, 255, 255]], [[0, 0, 0]], [[255, 0, 0], [0, 255, 0]],
        [[255, 0, 0]] * 5, [[10, 20, 30]] * 20, [[1, 2, 3]] * 21,
        [[1, 2, 3]] * 25, [[1, 2, 3]] * 40, [[i, i, i] for i in range(12)],
        [(7, 8, 9), (10, 11, 12)], [[0, 0, 0]] * 19, [[255, 255, 255]] * 18,
    ]
    di_cases = []
    for i in range(48):
        di_cases.append([AURA_DEVS[i % len(AURA_DEVS)], i % 8,
                         color_lists[i % len(color_lists)]])
    ensure(rng, di_cases, 54, lambda r: [
        r.choice(AURA_DEVS[:8]), r.randint(0, 7),
        [[r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]
         for _ in range(r.choice([0, 1, 2, 5, 19, 20, 21, 23]))]])
    run(rec, A + "direct", di_cases, call_direct)

    def call_colors(dev, slots):
        a = _aura_from_dev(dev)
        a._colors(slots)
        return list(a.h.writes)

    slot_lists = [
        [], [[0, [255, 0, 0]]], [[1, [0, 255, 0]], [2, [0, 0, 255]]],
        [[-1, [1, 2, 3]]], [[20, [1, 2, 3]]], [[19, [9, 8, 7]]],
        [[0, [1, 2, 3]], [0, [4, 5, 6]]], [[0, [1, 2, 3]], [20, [4, 5, 6]], [-1, [7, 8, 9]]],
        [[i, [i, i, i]] for i in range(19)], [[i, [i, 0, 0]] for i in range(21)],
        [[5, [1, 2, 3]]], [[19, [0, 0, 0]], [18, [1, 1, 1]]],
    ]
    cc_cases = []
    for i in range(48):
        cc_cases.append([AURA_DEVS[i % len(AURA_DEVS)], slot_lists[i % len(slot_lists)]])
    ensure(rng, cc_cases, 54, lambda r: [
        r.choice(AURA_DEVS[:6]),
        [[r.choice([-2, -1, 0, 1, 5, 18, 19, 20, 25]),
          [r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]]
         for _ in range(r.choice([0, 1, 2, 3, 5]))]])
    run(rec, A + "_colors", cc_cases, call_colors)

    # apply_cfg / _apply_cfg_aula3
    def apply_cfg_pool():
        pool = []
        m = _gen_mb_config()
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = "Breathing"; m["all"]["color"] = "#ff0000"
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = aura_mb.TEMP_MODE
        m["temp"]["colors"] = ["#ff0000", "#00ff00", "#0000ff"]
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = aura_mb.PRISM_MODE
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = False
        for i, p in enumerate(m["ports"].values()):
            p["mode"] = ["Static", aura_mb.TEMP_MODE, aura_mb.PRISM_MODE, "Breathing"][i]
            p["color"] = "#12abef"; p["brightness"] = 70; p["off"] = (i == 3)
        m["sel"] = "g3"
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = False
        for p in m["ports"].values():
            p["off"] = True
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = "Static"
        m["ports"]["g1"]["plug"] = "argb"; m["ports"]["g3"]["plug"] = "argb"
        for p in m["ports"].values():
            p["ch"] = 2; p["leds"] = 6
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = "Wave"
        m["all"]["brightness"] = 0; m["sel"] = "g2"; m["effect_base"] = 2
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = False; m["effect_base"] = "3"
        for p in m["ports"].values():
            p["mode"] = "Static"; p["color"] = "#abcdef"; p["leds"] = 60
        pool.append(m)
        m = _gen_mb_config(); m["sync"] = True; m["all"]["mode"] = "Static"
        m["all"]["color"] = "#112233"; m["ports"]["g4"]["off"] = True
        m["effect_base"] = None
        pool.append(m)
        pool.append({"mb_led": {}})
        m = _gen_mb_config(); m.pop("ports", None)
        pool.append(m)
        m = _gen_mb_config(); m["ports"] = None
        pool.append(m)
        pool.append(None)
        pool.append(5)
        pool.append([])
        return pool

    def call_apply(dev, m, only, commit):
        a = _aura_from_dev(dev)
        lines = a.apply_cfg(m, only=only, commit=commit)
        return {"frames": list(a.h.writes), "lines": lines}

    ac_ops = []
    for i, m in enumerate(apply_cfg_pool()):
        dev = AURA_DEVS[i % len(AURA_DEVS)]
        only = None
        if i % 3 == 1:
            only = ["g1"]
        elif i % 3 == 2:
            only = []
        ac_ops.append([dev, m, only, i % 2 == 0])
    # AULA3 apply
    for dev in AURA_DEVS:
        if not str(dev["fw"]).startswith("AULA3-"):
            continue
        for i, m in enumerate(apply_cfg_pool()[:8]):
            ac_ops.append([dev, copy.deepcopy(m), None if i % 2 else ["g2"], i % 2 == 0])
    ac_ops.extend([
        [aura_dev("AULA3-AR36", 4, 6, None), _gen_mb_config(), None, True],
        [aura_dev("AULA3-AR36", 4, 6, 2), _gen_mb_config(), ["g1"], False],
    ])
    ensure(rng, ac_ops, 66, lambda r: [
        r.choice(AURA_DEVS[:10]), copy.deepcopy(r.choice(apply_cfg_pool()[:11])),
        r.choice([None, ["g1"], ["g2"], [], ["g1", "g3"]]), r.choice([True, False])])
    ac_ops = ac_ops[:70]
    run(rec, A + "apply_cfg", ac_ops, call_apply, mutating=True)

    def call_a3(dev, m):
        a = _aura_from_dev(dev)
        lines = a._apply_cfg_aula3(m)
        return {"frames": list(a.h.writes), "lines": lines}

    a3_ops = []
    for dev in AURA_DEVS:
        for m in apply_cfg_pool()[:8]:
            a3_ops.append([dev, copy.deepcopy(m)])
    ensure(rng, a3_ops, 60, lambda r: [
        r.choice(AURA_DEVS), copy.deepcopy(r.choice(apply_cfg_pool()[:11]))])
    a3_ops = a3_ops[:64]
    run(rec, A + "_apply_cfg_aula3", a3_ops, call_a3)

    def call_sync(dev, m):
        a = _aura_from_dev(dev)
        a.sync_cfg(m)
        return a.effect_base

    sync_m_pool = []
    for eb in ["missing", None, "", 0, 2, -1, "3", " 4 ", "abc", [], True, False, 2.7,
               10 ** 18, [1], {}, NAN, INF]:
        m = _gen_mb_config()
        if eb != "missing":
            m["effect_base"] = eb
        sync_m_pool.append(m)
    sync_m_pool.extend([{}, None, 5, [], "abc", {"effect_base": ""}])
    sync_cases = []
    for i in range(56):
        dev = AURA_DEVS[i % len(AURA_DEVS)]
        m = copy.deepcopy(sync_m_pool[i % len(sync_m_pool)])
        sync_cases.append([dev, m])
    ensure(rng, sync_cases, 62, lambda r: [
        r.choice(AURA_DEVS),
        {"effect_base": r.choice([None, "", 0, 2, "3", "abc", True, False, [], 2.7]),
         "extra": 1}])
    run(rec, A + "sync_cfg", sync_cases, call_sync, mutating=True)
    return rec


# ============================================================ RAM LED =======

def add_ram(rec, rng):
    R = "ram_led."

    # hex2rgb
    pool = [None, "", "#", "##", "#fff", "fff", "#ffffff", "ffffff", "#FF00AA", "FF00AA",
            "#abc", "abc", "abcd", "#12", "#1234", "#1234567", "#12abef", "12abef",
            "  #fff  ", "\t#abc\n", "đỏ", "đỏđỏ", "0", "1", "12", "123", "255", "000",
            "0x1234", "#0x1234", "#g0g0g0", "gggggg", [], [1, 2, 3], {}, {"a": 1},
            0, 1, True, False, 5, 255, 10 ** 18, 2.5, NAN, INF, NINF, -0.0]
    run(rec, R + "hex2rgb", [(h,) for h in pool], lambda h: ene_dram.hex2rgb(h))

    # rgb2hex
    rgb_pool = [
        [0, 0, 0], [255, 255, 255], [255, 0, 0], [1, 2, 3], [256, -5, 300],
        [10.9, 20.2, 30.7], ["10", "20", "30"], [True, False, True],
        [0.5, 1.5, 2.5], [256, 0, 0], [0, 0, 256], [-1, -1, -1],
        [10 ** 18, 0, 0], [-10 ** 18, 0, 0], [1e300, 0, 0], [-0.0, 0, 0], [255.9, 0.1, 127.5],
        None, 5, "abc", "123", [1, 2], [1, 2, 3, 4], [], [1, 2, 3, 4, 5],
        [NAN, 0, 0], [INF, 0, 0], [NINF, 0, 0], [[1], [2], [3]], [None, 0, 0],
        [0, 0, None], ["abc", 0, 0], ["#fff", 0, 0], {}, True, False,
        [0, 0, 0.0], [255, 255, 255, 255], [-0.5, 0.5, -1.5], [1e-9, 2e-9, 3e-9],
    ]
    run(rec, R + "rgb2hex", [(x,) for x in rgb_pool], lambda rgb: ene_dram.rgb2hex(rgb))

    # _clamp_int
    v_pool = [0, 1, 2, 3, 50, 100, 101, -1, -100, 0.5, 1.5, 2.5, -2.5, 12.7, 99.5,
              "50", " 50 ", "50.5", "50.4", "-3", "+7", "abc", "", "đỏ", None,
              True, False, NAN, INF, NINF, -0.0, 10 ** 18, -10 ** 18, 1e300, [50], {}, (50,)]
    bounds = [(0, 100, 100), (0, 4, 2), (10, 60, 30), (-10, 200, 0), (50, 50, 1),
              (10, 5, 0), (0, 255, 7), (-100, -50, -60), (0, 100, 0)]
    ci_cases = []
    for i in range(48):
        v = v_pool[i % len(v_pool)]
        lo, hi, d = bounds[i % len(bounds)]
        ci_cases.append([v, lo, hi, d])
    run(rec, R + "_clamp_int", ci_cases,
        lambda v, lo, hi, default: ene_dram._clamp_int(v, lo, hi, default))

    # _norm_ram_led
    nrl = [
        {}, {"enabled": False}, {"enabled": 0}, {"enabled": 1}, {"enabled": "false"},
        {"enabled": None}, {"enabled": []}, {"enabled": {}}, {"enabled": "đỏ"},
        {"sync_mb": False}, {"sync_mb": 0}, {"sync_mb": "0"}, {"sync_mb": None},
        {"effect": "Breathing"}, {"effect": "STATIC"}, {"effect": " breathing "},
        {"effect": "spectrum"}, {"effect": "off"}, {"effect": "bogus"},
        {"effect": None}, {"effect": 0}, {"effect": ""}, {"effect": "đỏ"},
        {"effect": ["static"]}, {"effect": True},
        {"color": "#abc"}, {"color": "#ABCDEF"}, {"color": "ABCDEF"}, {"color": "#12"},
        {"color": "#1234567"}, {"color": "đỏ"}, {"color": None}, {"color": 0},
        {"color": 255}, {"color": True}, {"color": "#123456"}, {"color": "#fff"},
        {"brightness": "50"}, {"brightness": True}, {"brightness": False},
        {"brightness": None}, {"brightness": "abc"}, {"brightness": ""},
        {"brightness": -5}, {"brightness": 150}, {"brightness": 12.7}, {"brightness": 2.5},
        {"brightness": NAN}, {"brightness": INF}, {"brightness": -0.0},
        {"brightness": "50.5"}, {"brightness": 10 ** 18},
        {"speed": 0}, {"speed": 4}, {"speed": 5}, {"speed": -1}, {"speed": "3"},
        {"speed": "abc"}, {"speed": None}, {"speed": NAN}, {"speed": INF}, {"speed": True},
        {"extra": 1, "speed": 3}, {"enabled": True, "sync_mb": True, "effect": "flash",
                                    "color": "#00ff00", "brightness": 80, "speed": 1},
        {"enabled": "0", "sync_mb": [], "effect": "RAINBOW", "color": "#ABC",
         "brightness": "25", "speed": "0"},
        None, 5, [], "abc", True, 0, [1, 2], {"enabled": NAN},
    ]
    run(rec, R + "_norm_ram_led", [(m,) for m in nrl],
        lambda m: ene_dram._norm_ram_led(m), mutating=True)

    # fill_cfg
    fill_cases = [[{}], [{"ram_led": {}}], [{"ram_led": None}], [{"ram_led": 5}],
                  [{"ram_led": []}], [{"ram_led": "abc"}], [{"other": 1}],
                  [{"ram_led": {"effect": "breathing", "color": "#abc", "brightness": "50"}}],
                  [{"ram_led": {"enabled": False, "sync_mb": False, "extra": 1}}],
                  [{"ram_led": {"brightness": INF}}],
                  [{"ram_led": {"speed": INF}}],
                  [{"ram_led": {"color": "đỏ"}}],
                  [[]], [[None]], [[5]], [["abc"]], [[True]], [[0]], [[5.5]],
                  [[NAN]], [[INF]], [[[1]]]]
    ensure(rng, fill_cases, 46, lambda r: [
        {"ram_led": {"enabled": r.choice([True, False, 0, 1, "x"]),
                     "sync_mb": r.choice([True, False, 0, 1, None]),
                     "effect": r.choice(["static", "breathing", "flash", "spectrum",
                                         "rainbow", "off", "bogus", None, ""]),
                     "color": r.choice(["#abcdef", "#abc", "abcdef", "#12", "đỏ", None]),
                     "brightness": r.choice([100, 0, 50, "75", -3, 150, 2.5, NAN, "abc"]),
                     "speed": r.choice([0, 2, 4, "3", -2, NAN, "abc"])},
         "extra": 1}])
    run(rec, R + "fill_cfg", fill_cases, lambda cfg: ene_dram.fill_cfg(cfg), mutating=True)

    # main_led_state
    def mb_cfg_pool():
        pool = [
            None, {}, 5, "abc", [], [1, 2], True, False, 0,
            {},
            {"sync": True, "all": {"mode": "Static", "color": "#ff0000", "brightness": 100}},
            {"sync": True, "all": {"mode": "Breathing", "color": "#00ff00", "brightness": 50}},
            {"sync": True, "all": {"mode": "Wave", "color": "#0000ff", "brightness": 80}},
            {"sync": True, "all": {"mode": aura_mb.TEMP_MODE, "color": "#123456", "brightness": 70},
             "temp": {"colors": ["#ff0000", "#00ff00", "#0000ff"]}},
            {"sync": True, "all": {"mode": aura_mb.PRISM_MODE, "color": "#123456", "brightness": 70}},
            {"sync": True, "all": {"mode": "Tắt", "color": "#123456", "brightness": 70}},
            {"sync": True, "all": {"mode": "off", "color": "#123456", "brightness": 70}},
            {"sync": True, "all": {"mode": "Bogus", "color": "#123456", "brightness": 70}},
        ]
        m = aura_mb.default_cfg()
        m["sync"] = False
        for p in m["ports"].values():
            p["off"] = True
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = False
        m["sel"] = "g2"
        m["ports"]["g2"]["mode"] = "Static"
        m["ports"]["g2"]["color"] = "#00ff00"
        m["ports"]["g2"]["brightness"] = 20
        for pid in ("g1", "g3", "g4"):
            m["ports"][pid]["off"] = True
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = False
        m["sel"] = "g9"
        m["ports"]["g3"]["mode"] = "Breathing"
        m["ports"]["g3"]["color"] = "#abcdef"
        m["ports"]["g3"]["brightness"] = 90
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = True
        m["all"]["mode"] = aura_mb.TEMP_MODE
        m["temp"] = {"colors": []}
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = True
        m["all"]["mode"] = aura_mb.TEMP_MODE
        m["temp"] = {"colors": None}
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = True
        m["all"]["mode"] = "Static"
        m["all"]["color"] = "#ffffff"
        m["all"]["brightness"] = "not-int"
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = True
        m["all"]["mode"] = "Static"
        m["all"]["color"] = "#ffffff"
        m["all"]["brightness"] = NAN
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = True
        m["all"]["mode"] = "Static"
        m["all"]["color"] = 5
        pool.append(m)
        m = aura_mb.default_cfg()
        m["sync"] = False
        m["sel"] = "g1"
        m["ports"] = {}
        pool.append(m)
        pool.append(None)
        pool.append(5)
        return pool

    mls_ops = []
    temp_colors = [None, "", "#00ff00", "#abc", "đỏ", 0, False, [1, 2, 3], [10, 20, 30],
                   True, 5, NAN, {"0": 1}]
    pools = mb_cfg_pool()
    for i in range(48):
        mls_ops.append([pools[i % len(pools)], temp_colors[i % len(temp_colors)]])
    ensure(rng, mls_ops, 54, lambda r: [
        r.choice(pools[:20]),
        r.choice([None, "#00ff00", [r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]])])
    run(rec, R + "main_led_state", mls_ops,
        lambda mb_led, temp_color: ene_dram.main_led_state(mb_led, temp_color=temp_color))

    # resolve
    res_ops = []
    res_cfgs = [
        None, {}, 5, "abc", [], [1, 2], 0, False,
        {"ram_led": {}},
        {"ram_led": {"enabled": False}},
        {"ram_led": {"enabled": True, "sync_mb": False}},
        {"ram_led": {"enabled": True, "sync_mb": True}},
        {"ram_led": {"effect": "rainbow", "color": "#00ff00", "brightness": 50, "speed": 1}},
        {"ram_led": {"enabled": True, "sync_mb": True, "effect": "breathing",
                     "color": "#123456", "brightness": 10, "speed": 0},
         "mb_led": {"sync": True, "all": {"mode": "Wave", "color": "#ff0000", "brightness": 90}}},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": {"sync": True, "all": {"mode": "Static", "color": "#ff0000", "brightness": 90}}},
        {"ram_led": {"enabled": True, "sync_mb": True, "effect": "flash"},
         "mb_led": {"sync": True, "all": {"mode": "Bogus", "color": "#ff0000", "brightness": 90}}},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": {"sync": False, "sel": "g1", "ports": {"g1": {"mode": "Static", "color": "#00ff00",
                                                                 "brightness": 40, "off": False}},
                    "temp": {"colors": ["#abcdef"]}}},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": {"sync": False, "sel": "g1", "ports": {"g1": {"mode": "Tắt", "color": "#00ff00",
                                                                 "brightness": 40, "off": False}}}},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": {"sync": False, "sel": "g1", "ports": {"g1": {"mode": aura_mb.TEMP_MODE,
                                                                 "color": "#00ff00"}},
                    "temp": {"colors": ["#abcdef"]}}},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": 5},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": "abc"},
        {"ram_led": {"enabled": True, "sync_mb": True},
         "mb_led": {"sync": False, "ports": {}}},
        {"ram_led": {"enabled": True, "sync_mb": True}, "mb_led": None},
        {"ram_led": {"enabled": "0", "sync_mb": "0"}},
        {"ram_led": {"brightness": INF}},
    ]
    for i in range(48):
        res_ops.append([res_cfgs[i % len(res_cfgs)], temp_colors[i % len(temp_colors)]])
    ensure(rng, res_ops, 54, lambda r: [
        {"ram_led": {"enabled": r.choice([True, False, 0, 1]),
                     "sync_mb": r.choice([True, False, 0, 1]),
                     "effect": r.choice(["static", "breathing", "flash", "Bogus"]),
                     "color": r.choice(["#ff0000", "#abc", "đỏ"]),
                     "brightness": r.choice([100, 50, 0, "40"]),
                     "speed": r.choice([0, 2, 4])},
         "mb_led": r.choice(pools[:20])},
        r.choice([None, "#00ff00", [1, 2, 3]])])
    run(rec, R + "resolve", res_ops,
        lambda cfg, temp_color: ene_dram.resolve(cfg, temp_color=temp_color))

    # _swap_reg
    reg_pool = [0, 1, 0xFF, 0x100, 0x8020, 0x8021, 0x80A0, 0xFFFF, 0x10000, 0x123456,
                -1, -256, -65536, -65537, 2.7, 255.9, True, False, "0", "1", "0x1234",
                "abc", "", " 123 ", None, NAN, INF, NINF, -0.0, 10 ** 18, -10 ** 18,
                1e300, [], [1], {}, 0x8100, 0x8160, 0x1C02, 0x1000, 0x00FF, 0xFF00,
                0x7FFFFFFF, -0x80000000]
    run(rec, R + "_swap_reg", [(r,) for r in reg_pool], lambda reg: ene_dram._swap_reg(reg))

    # _decode_name
    raw_pool = [
        b"", b"\x00", b"\x00\x00", b"AUDA0-E6K5-0101\x00", b"AUMA0-E6K5-0101\x00",
        b"AUDA0-E6K5-0101", b" AUDA0 \x00x", b"abc\xffdef", b"\xffabc", b"  abc  \x00x",
        b"\xc3\xa9", b"\x80\x81", b"\x00\xff", b"abc\xff\x00", b"abc\xffdef\x00ghi",
        b"a\tb\nc\r", b"   \t\n", b"ABC\x00\xffdef", b"A" * 16, b"A" * 32,
        b"\xff" * 8, b"\x00" * 8, "đỏ".encode("utf-8"),
        "đỏ".encode("utf-8"), b"\x01\x02\x03", b"  ", b"\xff  abc  ", b"abc\xff  ",
        b"\x7fabc", b"abc\x7f", b"\xc3", b"\xa9", b"\xf0\x9f\x98\x80", b"z" * 31,
        b" AUDA \xff tail", b"AUMA\xff\x00tail", b"\xff\x00abc", b"abc\x00\xff",
        b"\x1cabc\x1f", b"\x0babc\x0c", 5, 0, 1, 3, -1,
        [65, 66, 67], [0x41, 0x00, 0x42], [0xFF, 0x41], [256], [-1], ["a"],
        "abc", "", "đỏ", [1, "a"], {},
    ]
    def call_decode(raw):
        return ene_dram._decode_name(bytes(raw) if isinstance(raw, list) else raw)

    run(rec, R + "_decode_name", [(raw,) for raw in raw_pool], call_decode)

    # _norm_colors
    colors_pool = [
        None, "#ff0000", "#abc", "ff0000", "đỏ", "", 5, True, [], [255, 0, 0],
        [1, 2, 3], (1, 2, 3), [1, 2], [1, 2, 3, 4], [[255, 0, 0]], [[255, 0, 0], [0, 255, 0]],
        [[1, 2, 3, 4]], [[1, 2]], ["#fff", "#000"], ["#fff", [1, 2, 3]],
        [[255.9, 0.5, 10.4]], [[-5, 300, 20]], [[True, False, True]],
        [True, False, True], [0.5, 1.5, 2.5], [[None, 0, 0]], [[NAN, 0, 0]],
        ["abc", "def", "ghi"], [["#fff", 1, 2]], [[[1, 2, 3]]], {"#fff": 1, "#000": 2},
        {"a": 1}, "abcdef", "123", [100, 200, 300], [[10, 20, 30], [40, 50, 60]],
        [[-1, -2, -3]], [[255, 255, 255]], [-5, 300, 20], [NAN, 0, 0],
        ["127.5", "0", "-3"], [[127.5, 0.5, 255.9]], [[10 ** 18, 0, 0]],
    ]
    bright_pool = [100, 0, 50, -10, 150, "50", " 25 ", "abc", "", None, NAN, INF, NINF,
                   -0.0, True, False, 2.5, 10 ** 18, [50], {}, "đỏ"]
    nc_cases = []
    for i in range(52):
        nc_cases.append([colors_pool[i % len(colors_pool)], bright_pool[i % len(bright_pool)]])
    nc_cases.extend([[None, 100], [[255, 255, 255], 50], [[[1, 2]], 100],
                     [[[1, 2, 3, 4]], 100], [[[NAN, 0, 0]], 100],
                     [[1, 2, 3], "abc"], [5, 100], ["đỏ", 100]])
    def call_norm_colors(colors, brightness):
        d = ene_dram.EneDram(log=lambda *_: None, buses_getter=lambda: [])
        return d._norm_colors(colors, brightness)

    ensure(rng, nc_cases, 60, lambda r: [
        r.choice([None, [r.randint(-10, 300) for _ in range(3)],
                  [[r.randint(-10, 300) for _ in range(3)] for _ in range(r.choice([1, 2, 3]))],
                  r.choice(["#abcdef", "#abc", "đỏ", [1, 2, 3]])]),
        r.choice([100, 50, 0, 75, r.uniform(-20, 140), "50", 2.5])])
    run(rec, R + "_norm_colors", nc_cases,
        call_norm_colors)

    # ---- Ene builders: thiet bi gia ----
    class FakeBus:
        def __init__(self, port):
            self.PortID = port
            self.tx = []

        def i2c_smbus_read_byte(self, addr):
            return 0

        def i2c_smbus_write_word_data(self, addr, cmd, word):
            self.tx.append(("write_word", addr, cmd, word))
            return 0

        def i2c_smbus_read_byte_data(self, addr, cmd):
            return 0

        def i2c_smbus_write_byte_data(self, addr, cmd, val):
            self.tx.append(("write_byte_data", addr, cmd, val))
            return 0

    def swap_reg(reg):
        return ((reg << 8) & 0xFF00) | ((reg >> 8) & 0xFF)

    def make_driver(devices):
        d = ene_dram.EneDram(log=lambda *_: None, buses_getter=lambda: [])
        d._devices = []
        d._verified = set()
        for dev in devices:
            bus = FakeBus(dev.get("bus_port", 0))
            devobj = {"bus": bus, "bus_port": int(dev.get("bus_port", 0)),
                      "addr": int(dev["addr"]), "name": dev.get("name", "AUDA0-TEST"),
                      "leds": int(dev.get("leds", 8))}
            d._devices.append(devobj)
            if dev.get("verified", True):
                d._verified.add((id(bus), devobj["addr"]))
        return d

    def writes_from_driver(d):
        out = []
        for dev in d._devices:
            bus = dev["bus"]
            pending = None
            for tx in bus.tx:
                if tx[0] == "write_word":
                    pending = (tx[1], swap_reg(tx[3]))
                elif tx[0] == "write_byte_data":
                    if pending is not None and pending[0] == tx[1]:
                        out.append([pending[0], pending[1], tx[3]])
                        pending = None
        return out

    ene_devs_pool = [
        [{"addr": 0x71, "leds": 8, "bus_port": 0}],
        [{"addr": 0x73, "leds": 4, "bus_port": 0}],
        [{"addr": 0x71, "leds": 8, "bus_port": 0}, {"addr": 0x73, "leds": 4, "bus_port": 0}],
        [{"addr": 0x71, "leds": 16, "bus_port": 1}, {"addr": 0x73, "leds": 1, "bus_port": 1}],
        [{"addr": 0x71, "leds": 8, "bus_port": 0, "verified": False}],
        [{"addr": 0x73, "leds": 4, "verified": False}],
        [{"addr": 0x78, "leds": 8}],
        [{"addr": 0x6F, "leds": 8}],
        [{"addr": 0x73, "leds": 8, "verified": True}],
        [],
    ]

    def call_apply(devices, effect, colors, speed, brightness):
        d = make_driver(copy.deepcopy(devices))
        d.apply(effect, colors, speed=speed, brightness=brightness)
        return writes_from_driver(d)

    ene_colors_pool = [
        (255, 0, 0), [255, 0, 0], [0, 255, 0], [10, 20, 30], ["#ff0000"], "#00ff00",
        "#abc", [[255, 0, 0]], [[255, 0, 0], [0, 0, 255]], [[1, 2, 3], [4, 5, 6], [7, 8, 9]],
        None, [], [[10, 20, 30, 40]], [["#fff", 1, 2]], [[-5, 300, 20]], [[NAN, 0, 0]],
        "đỏ", [True, False, True], [0.5, 1.5, 2.5], [[255.9, 0.1, 127.5]], 5,
        [[1, 2]], [[127, 0, 255]], ["#123456", [1, 2, 3]], [255, 0, 0, 0],
    ]
    effects_pool = ["static", "breathing", "flash", "spectrum", "rainbow", "off",
                    "STATIC", " static ", "bogus", "", None, 5, "đỏ"]
    apply_cases = []
    for i in range(48):
        apply_cases.append([copy.deepcopy(ene_devs_pool[i % len(ene_devs_pool)]),
                            effects_pool[i % len(effects_pool)],
                            copy.deepcopy(ene_colors_pool[i % len(ene_colors_pool)]),
                            [0, 1, 2, 3, 4, 5, -1, "2", None, NAN, True, 2.5][i % 12],
                            [100, 0, 50, 75, -10, 150, "50", "abc", None, NAN, INF, True][i % 12]])
    # dam bao co case hop le day du
    apply_cases.extend([
        [copy.deepcopy(ene_devs_pool[2]), "static", (255, 0, 0), 2, 100],
        [copy.deepcopy(ene_devs_pool[2]), "rainbow", [[255, 0, 0], [0, 255, 0]], 4, 50],
        [copy.deepcopy(ene_devs_pool[0]), "breathing", ["#123456"], 0, 0],
        [copy.deepcopy(ene_devs_pool[9]), "static", [255, 0, 0], 2, 100],
        [copy.deepcopy(ene_devs_pool[0]), "off", [1, 2, 3], 2, 100],
    ])
    ensure(rng, apply_cases, 56, lambda r: [
        copy.deepcopy(r.choice(ene_devs_pool[:4])),
        r.choice(["static", "breathing", "flash", "spectrum", "rainbow", "off"]),
        [r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)],
        r.randint(0, 4), r.choice([0, 25, 50, 75, 100])])
    run(rec, R + "apply", apply_cases, call_apply)

    def call_off(devices):
        d = make_driver(copy.deepcopy(devices))
        d.off()
        return writes_from_driver(d)

    off_cases = [[copy.deepcopy(ene_devs_pool[i % len(ene_devs_pool)])] for i in range(44)]
    off_cases.extend([[copy.deepcopy(ene_devs_pool[2])]] * 2)
    ensure(rng, off_cases, 48, lambda r: [copy.deepcopy(r.choice(ene_devs_pool[:4]))])
    run(rec, R + "off", off_cases, call_off)

    def call_restore(devices, states):
        d = make_driver(copy.deepcopy(devices))
        d.restore(copy.deepcopy(states))
        return writes_from_driver(d)

    base_state = {"bus_port": 0, "addr": 0x71, "leds": 8, "direct": 0, "mode": 5,
                  "speed": 2, "direction": 0, "colors": [[255, 0, 0]] * 8}
    state_pool = [
        [], None, {}, [base_state],
        [{"bus_port": 0, "addr": 0x71, "direct": 0, "mode": 2, "speed": 1,
          "colors": [[10, 20, 30]]}],
        [{"bus_port": 0, "addr": 0x73, "direct": 0, "mode": 1, "speed": 4,
          "direction": 2, "colors": [[1, 2, 3], [4, 5, 6]]}],
        [{"bus_port": 0, "addr": 0x73, "direct": 1, "mode": 1, "speed": 4,
          "direct_colors": [[9, 8, 7]], "colors": [[1, 2, 3]]}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": []}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": None}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "direct_colors": []}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "direct_colors": None}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": [[1, 2]]}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": [[1, 2, 3, 4]]}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": ["#ff0000"]}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": [[NAN, 0, 0]]}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "direct": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "direct": "x"}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": [[10.9, 0.1, 127.5]]}],
        [{"addr": 0x71, "mode": 0, "speed": 0}],
        [{"bus_port": 1, "addr": 0x71, "mode": 0, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "leds": 2, "mode": 0, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "colors": [[1, 2, 3]] * 3}],
        [{"bus_port": 0, "addr": 0x71, "mode": "abc", "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": None, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 300, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": -1, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": "2"}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": None}],
        [{"bus_port": 0, "addr": 0x73, "mode": 2, "speed": 2}],
        [{"bus_port": 0, "addr": 0x78, "mode": 0, "speed": 0}],
        [{"bus_port": 0, "addr": 0x71, "mode": 0, "speed": 0, "direction": 3}],
    ]
    restore_cases = []
    for i in range(48):
        devs = copy.deepcopy(ene_devs_pool[i % len(ene_devs_pool)])
        st = copy.deepcopy(state_pool[i % len(state_pool)])
        restore_cases.append([devs, st])
    restore_cases.extend([
        [copy.deepcopy(ene_devs_pool[2]), copy.deepcopy(state_pool[4])],
        [copy.deepcopy(ene_devs_pool[2]), copy.deepcopy(state_pool[5])],
        [copy.deepcopy(ene_devs_pool[0]), copy.deepcopy(state_pool[3])],
        [copy.deepcopy(ene_devs_pool[2]), copy.deepcopy(state_pool[0])],
    ])
    ensure(rng, restore_cases, 58, lambda r: [
        copy.deepcopy(r.choice(ene_devs_pool[:4])),
        [{"bus_port": 0, "addr": r.choice([0x71, 0x73]), "mode": r.randint(0, 5),
          "speed": r.randint(0, 4), "direct": r.choice([0, 1]),
          "colors": [[r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]],
          "direct_colors": [[r.randint(0, 255), r.randint(0, 255), r.randint(0, 255)]]}]])
    run(rec, R + "restore", restore_cases, call_restore)
    return rec


# ============================================================ FAN ===========

class _StepCtrl:
    def __init__(self, snap, touched):
        self.is_open = True
        self._touched = set(touched)
        self._snap = snap
        self.cmds = []

    def open(self, reprobe=False):
        return "Fake", 1

    def snapshot(self):
        return self._snap

    def set_pwm(self, idx, pct):
        self.cmds.append(["set_pwm", int(idx), pct])
        self._touched.add(int(idx))
        return True

    def set_bios(self, idx):
        self.cmds.append(["set_bios", int(idx)])
        self._touched.discard(int(idx))
        return True

    def restore_all_bios(self, only_touched=False):
        pass

    def close(self, restore_bios=True):
        pass


class _OneShotStop:
    def __init__(self):
        self.n = 0

    def is_set(self):
        self.n += 1
        return self.n > 1


class _FakeWake:
    def __init__(self):
        self.waits = []

    def clear(self):
        pass

    def wait(self, s):
        self.waits.append(s)


class _FakeTime:
    def __init__(self, seq):
        self.seq = list(seq)

    def monotonic(self):
        if len(self.seq) > 1:
            return self.seq.pop(0)
        return self.seq[0]


def run_fan_step(cfg, snap, temps, water_alarm, now, state):
    ctrl = _StepCtrl(copy.deepcopy(snap), state.get("touched", []))
    logs = []
    holder = {}

    def on_sample(sn, tp, targets):
        holder["targets"] = targets

    runner = fan_mb.FanRunner(ctrl, lambda: cfg, lambda: temps, log=logs.append,
                              on_sample=on_sample, water_alarm=lambda: bool(water_alarm))
    runner._last_sent = {int(k): v for k, v in state.get("last_sent", {}).items()}
    runner._eff_temp = {int(k): v for k, v in state.get("eff_temp", {}).items()}
    runner._last_write = state.get("last_write", 0.0)
    runner._water_seen = state.get("water_seen")
    runner._force = state.get("force", False)
    runner._identifying = {int(i): 999.0 for i in state.get("identifying", [])}
    runner._stop = _OneShotStop()
    runner._wake = _FakeWake()
    old_time = fan_mb.time
    fan_mb.time = _FakeTime([float(now), float(now) + 0.001])
    try:
        runner._run()
    finally:
        fan_mb.time = old_time
    targets = holder.get("targets", {})
    tgt_out = {}
    for k, v in targets.items():
        tgt_out[str(k)] = [v[0], v[1]]
    return {
        "cmds": ctrl.cmds,
        "targets": tgt_out,
        "state": {
            "last_sent": {str(k): runner._last_sent[k] for k in sorted(runner._last_sent)},
            "eff_temp": {str(k): runner._eff_temp[k] for k in sorted(runner._eff_temp)},
            "last_write": runner._last_write,
            "water_seen": runner._water_seen,
            "force": bool(runner._force),
            "identifying": sorted(runner._identifying.keys()),
            "touched": sorted(ctrl._touched),
        },
        "logs": logs,
    }


def add_fan(rec, rng):
    F = "fan."

    # default_channel
    idx_pool = [0, 1, 2, 3, 4, 5, 6, 7, -1, -2, 100, 2.0, 2.9, -1.5, NAN, INF, NINF,
                True, False, None, "0", "1", "6", "7", " 2 ", "abc", "", "đỏ",
                [0], {}, 10 ** 18, -10 ** 18, 1.0, 5.0, 6.0, 0.0, -0.0, (1,), 3.5, -0.5]
    run(rec, F + "default_channel", [(i,) for i in idx_pool],
        lambda idx: fan_mb.default_channel(idx))

    # _norm_points
    pts_pool = [
        None, [], [[35, 30]], [[35, 30], [50, 45]], copy.deepcopy(fan_mb.DEFAULT_POINTS),
        [[35, 30], [50, 45], [70, 72], [85, 100], [90, 100]],
        [[35, 30], [50, 45], [70, 72], [85, 100], [90, 100], [95, 100]],
        [[85, 100], [35, 30], [70, 72]], [[35, 30], [35, 40], [35, 50]],
        [[10, 10], [99, 200]], [[20, -10], [98, 300]], [[30.4, 30.6], [60.5, 40.5]],
        [["35", "30"], ["50", "45"]], [[NAN, 30], [50, 45]], [[INF, 30], [50, 45]],
        [[35, NAN], [50, 45]], [[35, INF], [50, 45]], [[35, 30, 99], [50, 45, 88]],
        [[35], [50, 45]], [[35, 30], [50]], [5, 6], "abc", 5, {}, {"a": 1},
        [[True, False], [False, True]], [[-5, 30], [120, 45]], [[20, 0], [98, 100]],
        [[35, 30]] * 6, [[36, 30], [37, 40], [38, 50]], [[-0.0, 30], [50.0, 45.0]],
        [[60, 50], [40, 30], [50, 40], [30, 20]], [[97, 100], [98, 90]],
        [[20, 20], [21, 20]], [[95, 50], [97, 60], [98, 70]],
    ]
    min_pool = [0, 20, 30, 50, 100, -5, 150, 2.5, "30", "abc", "", None, NAN, INF,
                True, False, [30], {}, 10 ** 18, "đỏ"]
    np_cases = []
    for i in range(52):
        np_cases.append([copy.deepcopy(pts_pool[i % len(pts_pool)]), min_pool[i % len(min_pool)]])
    ensure(rng, np_cases, 60, lambda r: [
        [[r.randint(15, 100), r.randint(-10, 110)] for _ in range(r.randint(0, 6))],
        r.choice([0, 20, 30, 50, -5, 150, "30", None, r.randint(0, 60)])])
    run(rec, F + "_norm_points", np_cases,
        lambda pts, min_pct: fan_mb._norm_points(pts, min_pct=min_pct))

    # fill_cfg
    fill_cases = [
        [{}], [{"mb_fan": {}}], [{"other": 1}], [{"mb_fan": {"sel": "2"}}],
        [{"mb_fan": {"sel": "9"}}], [{"mb_fan": {"sel": 2}}], [{"mb_fan": {"sel": None}}],
        [{"mb_fan": {"sel": "0", "hide_zero": False, "restore_on_exit": False}}],
        [{"mb_fan": {"preset": "quiet"}}],
        [{"mb_fan": {"channels": {}}}],
        [{"mb_fan": {"channels": {"0": {"mode": "fixed", "fixed": 70, "pump": True,
                                        "min_pct": 40, "source": "water", "hyst": 5.0,
                                        "points": [[28, 30], [40, 100]], "label": "Bơm",
                                        "spot": "w_pump1"}}}}],
        [{"mb_fan": {"channels": {"0": {"mode": "bogus"}}}}],
        [{"mb_fan": {"channels": {"0": {"source": "bogus"}}}}],
        [{"mb_fan": {"channels": {"0": {"spot": "bogus"}}}}],
        [{"mb_fan": {"channels": {"0": {"pump": True, "min_pct": 5, "fixed": 10}}}}],
        [{"mb_fan": {"channels": {"0": {"pump": True, "min_pct": 60, "fixed": 10}}}}],
        [{"mb_fan": {"channels": {"0": {"pump": True, "min_pct": 80, "fixed": 10}}}}],
        [{"mb_fan": {"channels": {"0": {"min_pct": "40", "fixed": "55", "hyst": "2.5"}}}}],
        [{"mb_fan": {"channels": {"0": {"min_pct": None, "fixed": None, "hyst": None}}}}],
        [{"mb_fan": {"channels": {"0": {"min_pct": "abc"}}}}],
        [{"mb_fan": {"channels": {"0": {"fixed": "abc"}}}}],
        [{"mb_fan": {"channels": {"0": {"fixed": NAN}}}}],
        [{"mb_fan": {"channels": {"0": {"fixed": INF}}}}],
        [{"mb_fan": {"channels": {"0": {"hyst": NAN}}}}],
        [{"mb_fan": {"channels": {"0": {"hyst": INF}}}}],
        [{"mb_fan": {"channels": {"0": {"hyst": "abc"}}}}],
        [{"mb_fan": {"channels": {"0": {"hyst": 0.1}}}}],
        [{"mb_fan": {"channels": {"0": {"hyst": 50}}}}],
        [{"mb_fan": {"channels": {"0": {"mode": "curve", "source": "water"}}}}],
        [{"mb_fan": {"channels": {"0": {"points": [[35, 30]]}}}}],
        [{"mb_fan": {"channels": {"7": {"mode": "fixed", "fixed": 80}}}}],
        [{"mb_fan": {"channels": {"0": {"extra": 1, "mode": "fixed"}}}}],
        [{"mb_fan": {"channels": {"10": {"mode": "fixed"}, "0": {"mode": "curve"},
                                   "1": {"mode": "bios"}}}}],
        [{"mb_fan": {"channels": {"0": 5}}}], [{"mb_fan": {"channels": {"0": None}}}],
        [{"mb_fan": {"channels": None}}], [{"mb_fan": {"channels": []}}],
        [{"mb_fan": {"channels": "abc"}}], [{"mb_fan": None}], [{"mb_fan": 5}],
        [{"mb_fan": []}], [{"mb_fan": "abc"}],
        [[]], [[None]], [[5]], [["abc"]], [[True]], [[0]],
    ]
    count_pool = [7, 8, 5, 0, 3, 9, -1, "7", 7.0, None, True, False, [7], NAN, INF, 7.9]
    fc_cases = []
    for i in range(48):
        cfgobj = copy.deepcopy(fill_cases[i % len(fill_cases)][0]) if isinstance(fill_cases[0][0], dict) else fill_cases[i % len(fill_cases)][0]
        fc_cases.append([cfgobj, count_pool[i % len(count_pool)]])
    fc_cases.extend([[{"mb_fan": {}}, 8], [{"mb_fan": {}}, 7], [{"mb_fan": {}}, 5],
                     [{"mb_fan": {}}, 9], [{"mb_fan": {}}, True]])
    def gen_fan_cfg(r):
        ch = {
            "mode": r.choice(["bios", "fixed", "curve", "x"]),
            "source": r.choice(["cpu", "gpu", "ram", "max", "ssd", "water", "x"]),
            "pump": r.choice([True, False, 0, 1, None]),
            "min_pct": r.choice([30, 10, 60, 80, "40", None]),
            "fixed": r.choice([50, 0, 100, "70", 2.5]),
            "hyst": r.choice([3.0, 0.5, 10.0, "2", None]),
            "points": r.choice([None, [[35, 30], [70, 80]], [[20, 100], [98, 20]]]),
            "spot": r.choice(["cpu_fan", "w_pump1", "x"]),
        }
        cfg = {"mb_fan": {"sel": r.choice(["0", "1", "9", 2, None]),
                          "channels": {str(r.randint(0, 8)): ch}}}
        return [cfg, r.choice([7, 8, 5, 9])]

    ensure(rng, fc_cases, 60, gen_fan_cfg)
    run(rec, F + "fill_cfg", fc_cases,
        lambda cfg, count: fan_mb.fill_cfg(cfg, count=count), mutating=True)

    # channel_name
    ch_cfgs = [
        {}, {"label": ""}, {"label": "  "}, {"label": " Quạt CPU "}, {"label": "đỏ"},
        {"label": None}, {"label": 0}, {"label": 5}, {"label": ["x"]}, {"label": False},
        {"label": True}, {"label": "#1"}, {"label": "\tQuạt\n"}, {"label": {}},
        None, 5, "abc", [], [1], True,
    ]
    cids = [0, "0", "1", 1, 2, 2.9, -1, "abc", "", None, True, False, 10 ** 18, NAN,
            INF, NINF, -0.0, 5.5, " 2 ", "đỏ", "0x1", "1.0", "01", [0], {}]
    cn_cases = []
    for i in range(52):
        cn_cases.append([cids[i % len(cids)], copy.deepcopy(ch_cfgs[i % len(ch_cfgs)])])
    ensure(rng, cn_cases, 60, lambda r: [
        r.choice([0, 1, 2, "0", "3", 2.5, None, "abc", True, ""]),
        r.choice([{}, {"label": ""}, {"label": " Quạt "}, {"label": r.choice([None, 5])}])])
    run(rec, F + "channel_name", cn_cases,
        lambda cid, ch_cfg: fan_mb.channel_name(cid, ch_cfg))

    # eval_curve
    ec_pts = [
        copy.deepcopy(fan_mb.DEFAULT_POINTS), None, [], [[35, 30]], [[35, 30], [50, 45]],
        [[35, 30], [50, 45], [70, 72], [85, 100]], [[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]],
        [[40, 20], [60, 80]], [[36, 30], [37, 40], [38, 50]], [[35, 30], [35, 45]],
        [[10, 10], [99, 200]], [[NAN, 30], [50, 45]], "abc", 5,
    ]
    ec_temps = [None, 0, 10, 20, 28, 30, 31, 34, 35, 37, 40, 50, 60, 70, 85, 98, 100, 1000,
                -10, NINF, INF, NAN, "35", " 35.5 ", "abc", "", True, False, -0.0, 1.5,
                [35], 10 ** 18, 1e300]
    floors = [0, 30, 50, -5, 150, "30", 2.5, None, NAN, True]
    ec_cases = []
    for i in range(54):
        ec_cases.append([copy.deepcopy(ec_pts[i % len(ec_pts)]), ec_temps[i % len(ec_temps)],
                         floors[i % len(floors)]])
    ensure(rng, ec_cases, 62, lambda r: [
        copy.deepcopy(r.choice(ec_pts[:10])),
        r.choice([None, r.uniform(0, 110), r.randint(0, 100), NAN, "35", 20.5]),
        r.choice([0, 30, 50, -5, 150, "30"])])
    run(rec, F + "eval_curve", ec_cases,
        lambda points, temp, pump_floor: fan_mb.eval_curve(points, temp, pump_floor))

    # pick_temp
    temp_dicts = [
        None, {}, {"cpu": 50}, {"gpu": 60.5}, {"cpu": None, "gpu": None},
        {"cpu": "70"}, {"cpu": "abc"}, {"cpu": NAN}, {"cpu": INF}, {"cpu": NINF},
        {"cpu": -0.0}, {"cpu": True}, {"cpu": [1]}, {"water": 31.5}, {"ram": 45},
        {"ssd": 40}, {"cpu": 70, "gpu": 60}, {"cpu": NAN, "gpu": 60},
        {"cpu": 60, "gpu": NAN}, {"cpu": "70", "gpu": "80"}, {"cpu": None, "gpu": 60},
        {"cpu": 50, "gpu": 60, "water": 30}, {"other": 42}, {"cpu": 10 ** 18},
        {"cpu": 1e300}, {"cpu": " 70 "}, {"cpu": ""}, {"cpu": False}, {"cpu": 0},
        [], [1], "abc", 5, 0, False, [], {"cpu": {}},
    ]
    sources = ["cpu", "gpu", "ram", "max", "ssd", "water", "bogus", "", None, 5,
               ["cpu"], {"a": 1}, True, "CPU", " cpu ", "đỏ"]
    pt_cases = []
    for i in range(54):
        pt_cases.append([sources[i % len(sources)], copy.deepcopy(temp_dicts[i % len(temp_dicts)])])
    ensure(rng, pt_cases, 62, lambda r: [
        r.choice(["cpu", "gpu", "ram", "max", "ssd", "water", "bogus"]),
        r.choice([None, {}, {"cpu": r.uniform(-10, 100)},
                  {"cpu": r.uniform(-10, 100), "gpu": r.uniform(-10, 100)},
                  {"water": r.uniform(20, 50)}, {"cpu": NAN, "gpu": 60}])])
    run(rec, F + "pick_temp", pt_cases, lambda source, temps: fan_mb.pick_temp(source, temps))

    # active_controlled
    af_cfgs = [
        None, {}, 5, "abc", [], {"channels": {}}, {"channels": None},
        {"channels": []}, {"channels": "abc"}, {"channels": {"0": {}}},
        {"channels": {"0": None}}, {"channels": {"0": 5}},
        {"channels": {"0": {"mode": "bios"}}}, {"channels": {"0": {"mode": "fixed"}}},
        {"channels": {"0": {"mode": "curve"}}}, {"channels": {"0": {"mode": "bios"},
                                                               "1": {"mode": "fixed"}}},
        {"channels": {"0": {"mode": None}}}, {"channels": {"0": {"mode": 5}}},
        {"channels": {"0": {"mode": "BIOS"}}}, {"channels": {"0": {"mode": "bogus"}}},
        {"other": 1}, {"channels": {"0": {"mode": "bios"}, "1": {"mode": "bios"}}},
        {"channels": {"9": {"mode": "curve"}}}, {"channels": {"x": {"mode": "fixed"}}},
    ]
    ac_cases = [[copy.deepcopy(af_cfgs[i % len(af_cfgs)])] for i in range(46)]
    ensure(rng, ac_cases, 52, lambda r: [
        r.choice(af_cfgs[:12]) if r.random() < 0.3 else
        {"channels": {str(i): {"mode": r.choice(["bios", "fixed", "curve", None, 5])}
                      for i in range(r.randint(0, 3))}}])
    run(rec, F + "active_controlled", ac_cases,
        lambda fcfg: fan_mb.active_controlled(fcfg))

    # ---- fan.step ----
    def _cfg(channels):
        return {"sel": "0", "hide_zero": True, "restore_on_exit": True,
                "preset": "", "channels": channels}

    def _ch(mode="curve", source="water", pump=False, min_pct=30, points=None,
            hyst=1.0, fixed=50, label=""):
        return {"label": label, "spot": "cpu_fan", "mode": mode, "fixed": fixed,
                "pump": pump, "min_pct": min_pct, "source": source,
                "points": copy.deepcopy(points if points is not None else fan_mb.DEFAULT_POINTS),
                "hyst": hyst}

    def _snap(items):
        out = []
        for i, (cid, idx, pwm, has_ctrl) in enumerate(items):
            out.append({"id": cid, "idx": idx, "hw_name": "Fan %s" % cid,
                        "rpm": 1000.0 + i, "pwm": pwm, "ctrl_mode": "Software",
                        "has_ctrl": has_ctrl})
        return out

    def _state(**kw):
        st = {"last_sent": {}, "eff_temp": {}, "last_write": 0.0, "water_seen": None,
              "force": False, "identifying": [], "touched": []}
        st.update(kw)
        return st

    step_cases = []
    now0 = 100.0
    # 1. curve water co nhiet
    step_cases.append([_cfg({"0": _ch(source="water")}), _snap([("0", 0, 30.0, True)]),
                       {"water": 28.0}, False, now0, _state()])
    step_cases.append([_cfg({"0": _ch(source="water")}), _snap([("0", 0, 30.0, True)]),
                       {"water": 28.0}, False, now0, _state(water_seen=True)])
    step_cases.append([_cfg({"0": _ch(source="water")}), _snap([("0", 0, 30.0, True)]),
                       {"water": 45.0}, True, now0, _state(water_seen=True)])
    step_cases.append([_cfg({"0": _ch(source="water")}), _snap([("0", 0, 72.0, True)]),
                       {}, False, now0, _state(last_sent={0: 72})])
    step_cases.append([_cfg({"0": _ch(source="water", pump=True)}), _snap([("0", 0, 30.0, True)]),
                       {}, False, now0, _state(water_seen=False)])
    step_cases.append([_cfg({"0": _ch(source="water", pump=True)}), _snap([("0", 0, 30.0, True)]),
                       {"water": 35.0}, False, now0, _state(water_seen=False)])
    step_cases.append([_cfg({"0": _ch(source="water", pump=False)}), _snap([("0", 0, 30.0, True)]),
                       {"water": 10.0}, False, now0, _state(water_seen=True)])
    # hyst
    for prev in (20.0, 28.0, 30.0, 34.0, 37.0, 40.0, 45.0):
        for raw in (20.0, 28.0, 30.0, 33.0, 34.0, 36.0, 37.0, 41.0):
            if len(step_cases) < 28:
                step_cases.append([_cfg({"0": _ch(source="water", hyst=1.0)}),
                                   _snap([("0", 0, prev, True)]), {"water": raw}, False,
                                   now0, _state(eff_temp={0: prev}, last_sent={0: int(prev)})])
    # fixed / bios / pump/cam bao
    step_cases.extend([
        [_cfg({"0": _ch(mode="fixed", fixed=70)}), _snap([("0", 0, 30.0, True)]),
         {"water": 28.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="fixed", fixed=10, pump=True, min_pct=40)}),
         _snap([("0", 0, 30.0, True)]), {}, False, now0, _state()],
        [_cfg({"0": _ch(mode="fixed", fixed=55, pump=True, min_pct=40)}),
         _snap([("0", 0, 55.0, True)]), {}, False, now0, _state(last_sent={0: 55})],
        [_cfg({"0": _ch(mode="fixed", fixed=55, pump=False, min_pct=40)}),
         _snap([("0", 0, 50.0, True)]), {}, False, now0, _state(last_sent={0: 55})],
        [_cfg({"0": _ch(mode="bios")}), _snap([("0", 0, 50.0, True)]), {}, False, now0,
         _state(last_sent={0: 50})],
        [_cfg({"0": _ch(mode="bios")}), _snap([("0", 0, 50.0, True)]), {}, False, now0,
         _state(touched=[0])],
        [_cfg({"0": _ch(mode="bios")}), _snap([("0", 0, 50.0, True)]), {}, False, now0,
         _state(last_sent={0: 50}, eff_temp={0: 35.0}, touched=[0])],
        [_cfg({"0": _ch(mode="bios")}), _snap([("0", 0, 50.0, True)]), {}, False, now0,
         _state()],
        [_cfg({"0": _ch(mode="curve", source="cpu", pump=True, min_pct=35)}),
         _snap([("0", 0, 40.0, True)]), {"cpu": 80.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="gpu")}),
         _snap([("0", 0, 40.0, True)]), {"gpu": 75.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="max")}),
         _snap([("0", 0, 40.0, True)]), {"cpu": 70.0, "gpu": 80.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="ram")}),
         _snap([("0", 0, 40.0, True)]), {"ram": 55.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="ssd")}),
         _snap([("0", 0, 40.0, True)]), {"ssd": 45.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="cpu")}),
         _snap([("0", 0, 40.0, True)]), {}, False, now0, _state(last_sent={0: 44})],
        [_cfg({"0": _ch(mode="curve", source="cpu", pump=True, min_pct=30)}),
         _snap([("0", 0, 40.0, True)]), {}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="cpu")}),
         _snap([("0", 0, 40.0, True)]), {"cpu": NAN}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="max")}),
         _snap([("0", 0, 40.0, True)]), {"cpu": NAN, "gpu": 60.0}, False, now0, _state()],
    ])
    # thresholds: khac >=1, drift >=3, periodic >30, force
    step_cases.extend([
        [_cfg({"0": _ch(mode="curve", source="water")}), _snap([("0", 0, 30.0, True)]),
         {"water": 40.0}, False, 130.0, _state(eff_temp={0: 40.0}, last_sent={0: 100},
                                               last_write=99.0)],
        [_cfg({"0": _ch(mode="curve", source="water")}), _snap([("0", 0, 30.0, True)]),
         {"water": 40.0}, False, 130.0, _state(eff_temp={0: 40.0}, last_sent={0: 100},
                                               last_write=99.0, water_seen=True)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 30.0, True)]),
         {}, False, 40.0, _state(last_sent={0: 50}, last_write=9.0)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 30.0, True)]),
         {}, False, 40.0, _state(last_sent={0: 50}, last_write=40.0)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 50.0, True)]),
         {}, False, 40.0, _state(last_sent={0: 50}, last_write=40.0)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 30.0, True)]),
         {}, False, 40.0, _state(last_sent={0: 50}, last_write=10.0)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 50.0, True)]),
         {}, False, 40.0, _state(last_sent={0: 50}, last_write=0.0, force=True)],
        [_cfg({"0": _ch(mode="fixed", fixed=50)}), _snap([("0", 0, 50.0, True)]),
         {}, False, 40.0, _state(force=True)],
    ])
    # bo qua: has_ctrl False, identifying, khong co cau hinh kenh
    step_cases.extend([
        [_cfg({"0": _ch(mode="fixed", fixed=60)}), _snap([("0", 0, 30.0, False)]),
         {}, False, now0, _state()],
        [_cfg({"0": _ch(mode="fixed", fixed=60)}), _snap([("0", 0, 30.0, True)]),
         {}, False, now0, _state(identifying=[0])],
        [_cfg({}), _snap([("0", 0, 30.0, True)]), {}, False, now0, _state()],
        [_cfg({}), _snap([]), {}, False, now0, _state()],
        [_cfg({"1": _ch(mode="fixed", fixed=60)}), _snap([("0", 0, 30.0, True)]),
         {}, False, now0, _state()],
    ])
    # nhieu kenh hon hop
    cfg_multi = _cfg({
        "0": _ch(mode="fixed", fixed=40, pump=True, min_pct=30),
        "1": _ch(mode="curve", source="water", hyst=2.0),
        "2": _ch(mode="bios"),
        "3": _ch(mode="curve", source="cpu", hyst=3.0),
    })
    step_cases.extend([
        [cfg_multi, _snap([("0", 0, 30.0, True), ("1", 1, 40.0, True),
                           ("2", 2, 50.0, True), ("3", 3, 60.0, True)]),
         {"water": 33.0, "cpu": 55.0}, False, now0,
         _state(last_sent={2: 50}, touched=[2], eff_temp={1: 33.0, 3: 55.0},
                water_seen=True)],
        [cfg_multi, _snap([("0", 0, 40.0, True), ("1", 1, 70.0, True),
                           ("2", 2, 50.0, True), ("3", 3, 60.0, True)]),
         {"water": 45.0, "cpu": 90.0}, True, 200.0,
         _state(last_sent={0: 40, 1: 70, 3: 60}, touched=[2])],
    ])
    # nhanh water_seen chuyen trang thai
    for seen in (None, True, False):
        for water_used in (True, False):
            c = _cfg({"0": _ch(mode="curve", source="water" if water_used else "cpu")})
            step_cases.append([c, _snap([("0", 0, 30.0, True)]),
                               {"water": 35.0} if water_used else {"cpu": 55.0},
                               False, now0, _state(water_seen=seen)])
    # mode khac "curve" voi source water? pump floor
    step_cases.extend([
        [_cfg({"0": _ch(mode="fixed", fixed=0, pump=True, min_pct=30)}),
         _snap([("0", 0, 30.0, True)]), {}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="cpu", points=[[20, 0], [98, 100]])}),
         _snap([("0", 0, 30.0, True)]), {"cpu": 20.0}, False, now0, _state()],
        [_cfg({"0": _ch(mode="curve", source="cpu", points=[[20, 0], [98, 100]])}),
         _snap([("0", 0, 30.0, True)]), {"cpu": 98.0}, False, now0, _state()],
    ])
    # pad du 60 ca hong
    while len(step_cases) < 62:
        i = len(step_cases)
        prev = (i * 7) % 50 + 20.0
        c = _cfg({"0": _ch(source="water", hyst=1.0, pump=bool(i % 2),
                           min_pct=20 + (i % 3) * 10)})
        step_cases.append([c, _snap([("0", 0, float((i * 3) % 100), True)]),
                           {"water": float(20 + (i * 5) % 30)} if i % 4 else {},
                           bool(i % 3 == 0), float(100 + i),
                           _state(eff_temp={0: float(prev)}, last_sent={0: int(prev)},
                                  water_seen=None if i % 5 == 0 else bool(i % 2),
                                  last_write=float(i * 2), force=bool(i % 11 == 0))])
    ensure(rng, step_cases, 90, lambda r: [
        _cfg({"0": {"label": "", "spot": "cpu_fan",
                    "mode": r.choice(["bios", "fixed", "curve"]),
                    "fixed": r.randint(0, 100), "pump": r.choice([True, False]),
                    "min_pct": r.choice([10, 30, 60]),
                    "source": r.choice(["cpu", "gpu", "ram", "max", "ssd", "water"]),
                    "points": copy.deepcopy(fan_mb.DEFAULT_POINTS),
                    "hyst": r.choice([1.0, 2.0, 3.0])}}),
        _snap([("0", 0, float(r.randint(0, 100)), True)]),
        r.choice([{}, {"water": r.uniform(20, 45)}, {"cpu": r.uniform(20, 95)},
                  {"gpu": r.uniform(20, 95)}, {"water": r.uniform(20, 45),
                                              "cpu": r.uniform(20, 95)}]),
        r.choice([True, False]), float(r.choice([10, 50, 100, 200])),
        _state(eff_temp={0: r.uniform(20, 60)} if r.random() < 0.5 else {},
               last_sent={0: r.randint(0, 100)} if r.random() < 0.5 else {},
               water_seen=r.choice([None, True, False]),
               last_write=float(r.choice([0, 50, 100])),
               force=r.choice([True, False]),
               identifying=[] if r.random() < 0.8 else [0],
               touched=[] if r.random() < 0.7 else [0])])
    step_cases = step_cases[:96]
    run(rec, F + "step", step_cases,
        lambda cfg, snap, temps, alarm, now, state: run_fan_step(
            cfg, snap, temps, alarm, now, state))
    return rec


# ============================================================ WATER =========

def add_water(rec, rng):
    W = "water."

    # fill_cfg
    cfg_cases = [
        [{}], [{"water": {}}], [{"other": 1}],
        [{"water": {"source": "auto"}}],
        [{"water": {"source": "T_Sensor"}}],
        [{"water": {"source": "  T_Sensor  "}}],
        [{"water": {"source": ""}}],
        [{"water": {"source": "   "}}],
        [{"water": {"source": None}}],
        [{"water": {"source": 5}}],
        [{"water": {"source": ["T_Sensor"]}}],
        [{"water": {"source": "đỏ"}}],
        [{"water": {"source": "Nước"}}],
        [{"water": {"source": "auto", "alarm_temp": 30}}],
        [{"water": {"source": "auto", "alarm_temp": 50}}],
        [{"water": {"source": "auto", "alarm_temp": 40.05}}],
        [{"water": {"source": "auto", "alarm_temp": 40.15}}],
        [{"water": {"source": "auto", "alarm_temp": 24.9}}],
        [{"water": {"source": "auto", "alarm_temp": 25.0}}],
        [{"water": {"source": "auto", "alarm_temp": 25.04}}],
        [{"water": {"source": "auto", "alarm_temp": 69.94}}],
        [{"water": {"source": "auto", "alarm_temp": 70.0}}],
        [{"water": {"source": "auto", "alarm_temp": 70.06}}],
        [{"water": {"source": "auto", "alarm_temp": 100}}],
        [{"water": {"source": "auto", "alarm_temp": -10}}],
        [{"water": {"source": "auto", "alarm_temp": None}}],
        [{"water": {"source": "auto", "alarm_temp": "40.5"}}],
        [{"water": {"source": "auto", "alarm_temp": " 40.5 "}}],
        [{"water": {"source": "auto", "alarm_temp": "abc"}}],
        [{"water": {"source": "auto", "alarm_temp": ""}}],
        [{"water": {"source": "auto", "alarm_temp": True}}],
        [{"water": {"source": "auto", "alarm_temp": False}}],
        [{"water": {"source": "auto", "alarm_temp": NAN}}],
        [{"water": {"source": "auto", "alarm_temp": INF}}],
        [{"water": {"source": "auto", "alarm_temp": NINF}}],
        [{"water": {"source": "auto", "alarm_temp": -0.0}}],
        [{"water": {"source": "auto", "alarm_temp": [40]}}],
        [{"water": {"source": "auto", "alarm_temp": {"v": 40}}}],
        [{"water": {"source": "auto", "alarm_temp": 10 ** 18}}],
        [{"water": {"alarm_pressure_mbar": None}}],
        [{"water": {"alarm_pressure_mbar": -50}}],
        [{"water": {"alarm_pressure_mbar": 0}}],
        [{"water": {"alarm_pressure_mbar": 600}}],
        [{"water": {"alarm_pressure_mbar": 601}}],
        [{"water": {"alarm_pressure_mbar": -601}}],
        [{"water": {"alarm_pressure_mbar": -600.04}}],
        [{"water": {"alarm_pressure_mbar": -600.05}}],
        [{"water": {"alarm_pressure_mbar": "50.5"}}],
        [{"water": {"alarm_pressure_mbar": "abc"}}],
        [{"water": {"alarm_pressure_mbar": ""}}],
        [{"water": {"alarm_pressure_mbar": True}}],
        [{"water": {"alarm_pressure_mbar": False}}],
        [{"water": {"alarm_pressure_mbar": NAN}}],
        [{"water": {"alarm_pressure_mbar": INF}}],
        [{"water": {"alarm_pressure_mbar": NINF}}],
        [{"water": {"alarm_pressure_mbar": -0.0}}],
        [{"water": {"alarm_pressure_mbar": [50]}}],
        [{"water": {"alarm_pressure_mbar": 10 ** 18}}],
        [{"water": {"source": "water", "alarm_temp": 38, "alarm_pressure_mbar": -55}}],
        [{"water": None}], [{"water": 5}], [{"water": []}], [{"water": "abc"}],
        [{"water": {"extra": 1}}], [[]], [[None]], [[5]], [["abc"]], [[True]], [[0]], [[1, 2]],
        [{"water": {"alarm_temp": 40, "alarm_pressure_mbar": None}}],
    ]
    ensure(rng, cfg_cases, 66, lambda r: [
        {"water": {"source": r.choice(["auto", "T_Sensor", " x ", "", None, 5]),
                   "alarm_temp": r.choice([None, 40.0, 25.0, 70.0, r.uniform(20, 75),
                                           "40.5", "abc", NAN, INF]),
                   "alarm_pressure_mbar": r.choice([None, -50, 0, 600, -601, r.uniform(-700, 700),
                                                    "-50.5", "abc", INF])}}])
    run(rec, W + "fill_cfg", cfg_cases, lambda cfg: water_cfg.fill_cfg(cfg),
        mutating=True)

    # default_curve
    run(rec, W + "default_curve", [()], lambda: water_cfg.default_curve())

    # evaluate_alarm
    w_pool = [
        None, {}, {"alarm_temp": 40.0}, {"alarm_temp": 40}, {"alarm_temp": None},
        {"alarm_temp": "40.5"}, {"alarm_temp": " 40.5 "}, {"alarm_temp": "abc"},
        {"alarm_temp": ""}, {"alarm_temp": True}, {"alarm_temp": False},
        {"alarm_temp": NAN}, {"alarm_temp": INF}, {"alarm_temp": NINF},
        {"alarm_pressure_mbar": -50}, {"alarm_pressure_mbar": None},
        {"alarm_pressure_mbar": "-50.5"}, {"alarm_pressure_mbar": "abc"},
        {"alarm_pressure_mbar": ""}, {"alarm_pressure_mbar": True},
        {"alarm_pressure_mbar": False}, {"alarm_pressure_mbar": NAN},
        {"alarm_pressure_mbar": INF}, {"alarm_pressure_mbar": NINF},
        {"alarm_temp": 40.0, "alarm_pressure_mbar": -50.0},
        {"alarm_temp": None, "alarm_pressure_mbar": -50.0},
        {"alarm_temp": 40.0, "alarm_pressure_mbar": None},
        {"alarm_temp": "abc", "alarm_pressure_mbar": -50.0},
        {"alarm_temp": 40.0, "alarm_pressure_mbar": "abc"},
        {"alarm_temp": 39.9, "alarm_pressure_mbar": -49.9},
        5, "abc", [], [1], {}, "", True, False, 0,
    ]
    temps_pool = [None, 0, 25, 40, 40.0, 40.1, 41, 45, 50, 70, 71, 100, -10, NAN, INF, NINF,
                  -0.0, "41", " 41.5 ", "abc", "", True, False, [41], {}, 10 ** 18, 1e300]
    press_pool = [None, -600, -100, -50.1, -50.05, -50.04, -50, -49.9, 0, 50, 600,
                  -601, NAN, INF, NINF, -0.0, "-50.5", "-50.1", "abc", "", True, False,
                  [-51], 10 ** 18]
    ea_cases = []
    for i in range(56):
        ea_cases.append([temps_pool[i % len(temps_pool)], press_pool[(i * 3 + 1) % len(press_pool)],
                         copy.deepcopy(w_pool[i % len(w_pool)])])
    ea_cases.extend([
        [40.05, None, {"alarm_temp": 40}], [40.04, None, {"alarm_temp": 40}],
        [30, -50.05, {"alarm_pressure_mbar": -50}], [30, -50.04, {"alarm_pressure_mbar": -50}],
        [41, -60, {"alarm_temp": 40, "alarm_pressure_mbar": -50}],
        [None, -60, {"alarm_temp": 40, "alarm_pressure_mbar": -50}],
        [30, None, []], [30, -60, []], [30, -60, 0], [30, -60, 5],
    ])
    ensure(rng, ea_cases, 66, lambda r: [
        r.choice([None, r.uniform(20, 80), NAN, "41", r.randint(0, 80)]),
        r.choice([None, r.uniform(-700, 100), -50.0, "abc", NAN]),
        r.choice([None, {}, {"alarm_temp": r.choice([40.0, 30.0, None])},
                  {"alarm_pressure_mbar": r.choice([-50.0, 0, None])},
                  {"alarm_temp": 40.0, "alarm_pressure_mbar": -50.0}])])
    run(rec, W + "evaluate_alarm", ea_cases,
        lambda temp, pm, w: water_cfg.evaluate_alarm(temp, pm, w))

    # temp_targets
    T = temp_led.TEMP_MODE
    gc_pool = [
        {}, {"rgb_sync": True}, {"rgb_sync": False},
        {"rgb_mode": T}, {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 0},
        {"rgb_mode": T, "rgb_colors": ["#ff0000", "#00ff00"], "rgb_brightness": 50},
        {"rgb_mode": T, "rgb_colors": [], "rgb_brightness": 80},
        {"rgb_mode": T, "rgb_colors": None, "rgb_brightness": 80},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"]},
        {"rgb_mode": T, "rgb_brightness": 80},
        {"rgb_mode": "Static", "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90, "off": True}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90, "off": False}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90, "off": 0}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": "Static", "colors": ["#ff0000"], "brightness": 90}]},
        {"rgb_mode": "Static", "rgb_zones": []},
        {"rgb_mode": "Static", "rgb_zones": None},
        {"rgb_mode": "Static", "rgb_zones": "abc"},
        {"rgb_mode": "Static", "rgb_zones": 5},
        {"rgb_mode": "Static", "rgb_zones": [None]},
        {"rgb_mode": "Static", "rgb_zones": [{}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"]}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "brightness": 90}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90},
                                             {"mode": T, "colors": ["#00ff00"], "brightness": 10}]},
        {"rgb_mode": "Static", "rgb_zones": [{"mode": T, "colors": ["#ff0000"], "brightness": 90},
                                             {"mode": "Static", "colors": ["#00ff00"], "brightness": 10},
                                             {"mode": T, "colors": ["#0000ff"], "brightness": 20, "off": False},
                                             {"mode": T, "colors": ["#ffffff"], "brightness": 30},
                                             {"mode": T, "colors": ["#000000"], "brightness": 40}]},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": [[1, 2], [3]]},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": []},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": None},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": "abc"},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": [[10], [20], [30]]},
        {"rgb_mode": T, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zone_map": {"a": [1]}},
        {"rgb_mode": T, "rgb_sync": 0, "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": T, "rgb_sync": "0", "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": T, "rgb_sync": None, "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": T, "rgb_sync": [], "rgb_colors": ["#ff0000"], "rgb_brightness": 100},
        {"rgb_mode": T, "rgb_sync": False, "rgb_colors": ["#ff0000"], "rgb_brightness": 100,
         "rgb_zones": [{"mode": T, "colors": ["#00ff00"], "brightness": 30}]},
        {"rgb_mode": "Static", "rgb_sync": False, "rgb_zones": [{"mode": T, "colors": ["#00ff00"], "brightness": 30}],
         "rgb_zone_map": [[9]]},
        {"rgb_mode": "Static", "rgb_sync": False, "rgb_zones": [],
         "rgb_zone_map": [[9], [8], [7], [6], [5]]},
        None, 5, "abc", [], [1],
    ]
    run(rec, W + "temp_targets", [[gc] for gc in gc_pool],
        lambda gc: temp_led.temp_targets(gc))
    ensure(rng, [], 0, lambda r: None)

    # _hex
    hex_pool = ["#ff0000", "ff0000", "#FF00AA", "#abc", "abc", "#12", "12", "",
                "#", "##", "  #ff0000", "#ff0000 ", "# ff0000", "zzzzzz", "#zzzzzz",
                "#ff00gg", "#12ab", "12345678", "#1234567890", "đỏ", "đỏđỏđỏ",
                "ＦＦ0000", None, 0, 1, True, False, 5, [], [1, 2, 3], {}, NAN, INF,
                -0.0, "#000000", "#ffffff", "abcdef", "ABCDEF", "#0f0f0f", "0f0f0f",
                "fffff", "#fffff", "123", "1234", "#000", "000", "  ", "\t#fff"]
    run(rec, W + "_hex", [(h,) for h in hex_pool], lambda h: temp_led._hex(h))

    # gradient (temp_led)
    g_cols = [
        ["#ff0000", "#00ff00", "#0000ff"], ["#3fb6e8", "#ff9a1f", "#ff0a2b"],
        ["#fff", "#000", "#f00"], ["#ff0000"], ["#ff0000", "#00ff00"],
        ["#ff0000", "#00ff00", "#0000ff", "#ffffff"], [], None, "abcdef",
        ["#ff0000", None, "#0000ff"], ["đỏ", "#00ff00", "#0000ff"],
        ["#ff0000", "#00ff00", "#zzzzzz"], ["#abc", "#def", "#123"],
        5, ["#ff0000", "#00ff00", "#0000ff", "#000000"],
    ]
    g_temps = [0, 20, 28, 35, 40, 45, 50, 60, 80, 100, -10, 1000, 0.5, 2.5, NAN, INF,
               NINF, -0.0, True, False, "50", "abc", None, 10 ** 18, 35.0, 60.0]
    tg_cases = []
    for i in range(50):
        tg_cases.append([g_temps[i % len(g_temps)], g_temps[(i * 3 + 1) % len(g_temps)],
                         g_temps[(i * 5 + 2) % len(g_temps)], g_cols[i % len(g_cols)]])
    ensure(rng, tg_cases, 58, lambda r: [
        r.choice([r.uniform(-20, 120), r.randint(-10, 100), NAN, INF, -0.0]),
        r.choice([20, 30, 35, 0, 80, NAN]),
        r.choice([60, 80, 40, 100, 20, NAN]),
        r.choice([["#ff0000", "#00ff00", "#0000ff"], ["#3fb6e8", "#ff9a1f", "#ff0a2b"],
                  ["#fff", "#000"], ["#ff0000"]])])
    run(rec, W + "gradient", tg_cases,
        lambda t, lo, hi, colors: temp_led.gradient(t, lo, hi, colors))

    # _quant
    q_rgb = [(0, 0, 0), (255, 255, 255), (255, 0, 0), (10, 20, 30), (1, 2, 3),
             (0, 0), (0, 0, 0, 0), [1.5, 2.5, 3.5], [-5, 300, 10], [NAN, 0, 0],
             [INF, 0, 0], [NINF, 0, 0], "abc", "123", 5, None, [], {}, True,
             [True, False, True], [-0.0, 0, 0], [10 ** 18, 0, 0], [1e300, 0, 0],
             {"0": 1}, [255.9, 0.1, 127.5], [-1, -8, -9], [7, 8, 9], [15, 16, 17]]
    q_step = [8, 1, 2, 6, 0, -8, 8.0, 2.5, 0.5, "8", "abc", "", None, True, False,
              NAN, INF, NINF, -0.0, 10 ** 18, [8], {}, "đỏ"]
    q_cases = []
    for i in range(56):
        q_cases.append([q_rgb[i % len(q_rgb)], q_step[i % len(q_step)]])
    ensure(rng, q_cases, 64, lambda r: [
        r.choice([(r.randint(-20, 300), r.randint(-20, 300), r.randint(-20, 300)),
                  [r.uniform(-20, 300) for _ in range(3)], "abc", 5]),
        r.choice([8, 4, 16, r.randint(1, 20), 8.0, 2.5, 0, -4, r.choice([NAN, True])])])
    run(rec, W + "_quant", q_cases, lambda rgb, step: temp_led._quant(rgb, step))
    return rec


def main(argv=None):
    ap = argparse.ArgumentParser(description="Ghi mau parity LED/quat/nuoc")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args(argv)
    rng = random.Random(args.seed)
    rec = Rec()
    add_aura(rec, rng)
    add_ram(rec, rng)
    add_fan(rec, rng)
    add_water(rec, rng)
    lines = [json.dumps(o, ensure_ascii=False, separators=(",", ":")) for o in rec.lines]
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        for ln in lines:
            f.write(ln + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
