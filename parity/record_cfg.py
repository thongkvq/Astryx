#!/usr/bin/env python3
"""Ghi mau hanh vi Python cho parity_cfg: cau hinh (rog_lcd, astryx_api, ota)
va bo cuc TURZX (turzx_screen).

Cach goi: python3 parity/record_cfg.py --seed N --out parity/cfg.jsonl
Moi dong: {"fn": "<module>.<ham>", "args": [...], "out": ...} hoac "err": "TenLoi".
Ham sua tham so tai cho co them "args_after". So thuc dac biet ghi
{"$f": "nan"|"inf"|"-inf"|"-0.0"}, bytes ghi {"$b": hex}.

Script goi thang ham Python goc. Gio/moi truong/thu muc tam deu co dinh hoac
khong xuat hien trong ket qua; cung seed cho ra cung file tung byte.
"""

import argparse
import collections
import contextlib
import copy
import io
import json
import math
import os
import random
import shutil
import sys
import tempfile
import threading
import uuid
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import astryx_api  # noqa: E402
import aura_mb  # noqa: E402
import ene_dram  # noqa: E402
import fan_mb  # noqa: E402
import ota  # noqa: E402
import rog_lcd as RL  # noqa: E402
import turzx_screen as TS  # noqa: E402
import water_cfg  # noqa: E402

NAN = float("nan")
INF = float("inf")
NINF = float("-inf")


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


def run1(rec, fn, cases, call, mutating=False):
    run(rec, fn, [[c] for c in cases], call, mutating=mutating)


def cases40(rng, fixed, gen):
    cases = [copy.deepcopy(x) for x in fixed]
    while len(cases) < 40:
        cases.append(copy.deepcopy(gen(rng)))
    return cases


def rng_for(seed, name):
    return random.Random((seed * 1000003) ^ zlib.crc32(name.encode("utf-8")))


# ============================================================ du lieu gia ===

WORDS = [
    "", "fake", "FAKE", "Astryx", "RogLcd", "  pad  ", "1", "-2", "0.5",
    "true", "null", "điện", "Điện", "naïve", "naive", "a_b", "CLAUDE",
    "GPU", "cpu_temp", "Theo nhiệt độ", "2 dòng", "Nhieu", "#fff", "x y z",
    "上", "🙂", "\n", "\t", "q\"uote", "back\\slash", "a,b", "%", "º",
]
FLOAT_EDGES = [
    0.0, -0.0, 1.0, -1.0, 0.1, 1 / 3, 2 / 3, 1e15, 1e16, 9.999999999999998e15,
    1e-4, 1e-5, 1e-6, 1.2345678901234567e20, 1e20, 1e-300, 5e-324,
    1.7976931348623157e308, 123456.789, 2.5, 3.5, 2.675, 1e100, 1.5e-7,
    100.0, 1000000.0, 0.0001, 0.00001, NAN, INF, NINF, -2.2250738585072014e-308,
    1234567890123456789.0, 99.99, 1.0000000000000002,
]
IN_VALUES = [
    None, True, False, 0, 1, -1, 2, 7, 42, 80, 100, 255, 1000, -100, 2**31,
    10**12, 0.0, -0.0, 0.5, 1.0, 1.5, -2.5, 0.1, 1e16, 1e-5, 123.456,
    "cpu_temp", "fan_0", "", "  ", "abc",
]
LEGACY_SENSORS = [
    "[Tong hop] CPU Package (Tctl/Tdie)",
    "[Tong hop] CPU Package extra",
    "[Tong hop] RAM nong nhat (SPD Hub)",
    "[Tu doc] Foo",
    "[Co ban] Bar",
    "[Tong hop] CPU Package (Tctl/Tdie) tail",
]
TINY_LAYOUT = {
    "name": "Fake layout",
    "orient": "landscape",
    "background": {"type": "color", "value": "#05070c", "fit": "cover"},
    "widgets": [],
}


def rand_str(rng):
    if rng.random() < 0.7:
        return rng.choice(WORDS)
    chars = "abcXYZ 0123_-đĐáàảãạếềểễệốồổỗộơưăâêôíìỉĩịúùủũụýỳỷỹỵ"
    return "".join(rng.choice(chars) for _ in range(rng.randrange(0, 8)))


def rand_json(rng, depth=0, special=False):
    r = rng.random()
    if depth >= 3:
        r = min(r, 0.79)
    if r < 0.12:
        return None
    if r < 0.24:
        return rng.choice([True, False])
    if r < 0.42:
        return rng.choice(IN_VALUES[:15])
    if r < 0.64:
        if special and rng.random() < 0.35:
            return rng.choice([NAN, INF, NINF, -0.0])
        return rng.choice(FLOAT_EDGES[:20])
    if r < 0.82:
        return rand_str(rng)
    if r < 0.91:
        return [rand_json(rng, depth + 1, special) for _ in range(rng.randrange(0, 4))]
    keys = ["alpha", "beta", "z", "a", "k1", "đ", "x y"]
    rng.shuffle(keys)
    return {k: rand_json(rng, depth + 1, special) for k in keys[: rng.randrange(0, 4)]}


# ====================================================== thu muc tam / env ===

TMP_BASES = [
    "parity_tmp_cfg/a1",
    "parity_tmp_cfg/a2",
    "parity_tmp_cfg/nested/a3",
    "parity_tmp_cfg//a4",
    "parity_tmp_cfg/./a5",
    "parity_tmp_cfg",
]


def cleanup_tmp():
    shutil.rmtree("parity_tmp_cfg", ignore_errors=True)


class FakeEnv:
    KEYS = ("APPDATA", "HOME", "USERPROFILE")

    def __init__(self, env):
        self.env = env

    def __enter__(self):
        self.old = {k: os.environ.get(k) for k in self.KEYS}
        for k in self.KEYS:
            if k in self.env:
                os.environ[k] = self.env[k]
            else:
                os.environ.pop(k, None)
        return self

    def __exit__(self, *exc):
        for k, v in self.old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


def _write_config(td, text):
    d = os.path.join(td, "RogLcdStudio")
    os.makedirs(d, exist_ok=True)
    p = os.path.join(d, "config.json")
    with open(p, "w", encoding="utf-8", newline="") as f:
        f.write(text)
    return p


def _read_config(td):
    p = os.path.join(td, "RogLcdStudio", "config.json")
    if not os.path.isfile(p):
        return None
    with open(p, "rb") as f:
        return f.read().decode("utf-8")


# ============================================== config: config_path ========


def cfg_config_path(env):
    cleanup_tmp()
    try:
        with FakeEnv(env):
            return RL.config_path()
    finally:
        cleanup_tmp()


def gen_env(rng):
    b = rng.choice(TMP_BASES)
    kind = rng.randrange(7)
    if kind == 0:
        return {"APPDATA": b}
    if kind == 1:
        return {"APPDATA": b + "/"}
    if kind == 2:
        return {"HOME": b}
    if kind == 3:
        return {"APPDATA": "", "HOME": b}
    if kind == 4:
        return {"APPDATA": b, "HOME": rng.choice(TMP_BASES)}
    if kind == 5:
        return {"APPDATA": b + "//sub/"}
    return {"APPDATA": b + "/sub"}


ENV_FIXED = [
    {"APPDATA": "parity_tmp_cfg/e1"},
    {"APPDATA": "parity_tmp_cfg/e2/"},
    {"APPDATA": "parity_tmp_cfg//e3"},
    {"APPDATA": "parity_tmp_cfg/./e4"},
    {"HOME": "parity_tmp_cfg/h1"},
    {"APPDATA": "", "HOME": "parity_tmp_cfg/h2"},
    {"APPDATA": "parity_tmp_cfg/e5", "HOME": "parity_tmp_cfg/h5"},
    {"APPDATA": "parity_tmp_cfg/e6", "USERPROFILE": "parity_tmp_cfg/up6"},
    {"HOME": "parity_tmp_cfg/h6", "USERPROFILE": "parity_tmp_cfg/up6"},
    {"APPDATA": "parity_tmp_cfg/sub/deep"},
]

# ============================================== config: _migrate ===========


def gen_migrate_cfg(rng):
    cfg = {}
    if rng.random() < 0.92:
        live = {}
        if rng.random() < 0.92:
            if rng.random() < 0.07:
                live["rows"] = rng.choice([5, [1], [None], [{"sensor": ["x"]}], {"sensor": "x"}])
            else:
                rows = []
                for _ in range(rng.randrange(0, 5)):
                    r = {}
                    if rng.random() < 0.9:
                        r["label"] = rng.choice(["CPU", "RAM", "", "Fake", 5, None, True])
                    if rng.random() < 0.85:
                        r["sensor"] = rng.choice(LEGACY_SENSORS + ["", "cpu_temp", 5, None, True])
                    if rng.random() < 0.4:
                        r["fmt"] = rng.choice(["", "{:.0f}", 5])
                    rows.append(r)
                live["rows"] = rows
        if rng.random() < 0.75:
            live["layout"] = rng.choice(
                ["2 dong", "Nhieu dong", "Nhieu", "dòng 2", "layout", "", None, 5,
                 "Nhieu dong 2", "2 dong Nhieu"]
            )
        if rng.random() < 0.1:
            live["theme"] = rng.choice([0, 1, True, None, "x"])
        cfg["live"] = live
    if rng.random() < 0.85:
        if rng.random() < 0.07:
            cfg["gpu"] = rng.choice([None, {}, 0, "", [], 5, "gpu"])
        else:
            g = {}
            if rng.random() < 0.65:
                if rng.random() < 0.08:
                    g["temp_led"] = rng.choice([None, 5, "gpu", []])
                else:
                    tl = {}
                    if rng.random() < 0.9:
                        tl["source"] = rng.choice(LEGACY_SENSORS + ["gpu", "", None, 5, True])
                    if rng.random() < 0.5:
                        tl["t_low"] = rng.choice([30.0, 35, 40.5])
                    g["temp_led"] = tl
            if rng.random() < 0.75:
                if rng.random() < 0.1:
                    g["rgb_mode"] = rng.choice([["Theo nhiet do"], {"m": "Theo nhiet do"}])
                else:
                    g["rgb_mode"] = rng.choice(
                        ["Static", "Theo nhiet do", "Theo nhiệt độ", None, 5, "off", True]
                    )
            if rng.random() < 0.75:
                if rng.random() < 0.1:
                    g["rgb_zones"] = rng.choice([None, 0, "", {}, 5])
                else:
                    zones = []
                    for _ in range(rng.randrange(0, 4)):
                        if rng.random() < 0.85:
                            z = {}
                            if rng.random() < 0.8:
                                if rng.random() < 0.1:
                                    z["mode"] = rng.choice([["x"], {"x": 1}])
                                else:
                                    z["mode"] = rng.choice(["Theo nhiet do", "Theo nhiệt độ", "Static", None, 5])
                            if rng.random() < 0.4:
                                z["off"] = rng.choice([True, False, 0, 1])
                            zones.append(z)
                        else:
                            zones.append(rng.choice([None, 5, "x", [1]]))
                    g["rgb_zones"] = zones
            if rng.random() < 0.3:
                g["extra_fake"] = rand_json(rng, 1)
            cfg["gpu"] = g
    if rng.random() < 0.35:
        cfg["unknown_key"] = rand_json(rng, 1)
    if rng.random() < 0.25:
        cfg["brightness"] = rng.choice([80, 55, 0, None, "80", True])
    return cfg


MIGRATE_FIXED = [
    [{}],
    [{"live": {}}],
    [{"live": {"rows": []}}],
    [{"live": {"rows": [{"sensor": "[Tong hop] CPU Package (Tctl/Tdie)"}]}}],
    [{"live": {"rows": [{"sensor": "[Tong hop] CPU Package extra", "label": "X"},
                        {"sensor": "[Tong hop] RAM nong nhat (SPD Hub)"},
                        {"sensor": "[Tu doc] abc"}, {"sensor": "[Co ban] def"},
                        {"sensor": "other"}, {"label": "no sensor"},
                        {"sensor": 5}, {"sensor": None}, {"sensor": True}]}}],
    [{"live": {"rows": [{"sensor": "[Tong hop] CPU"}]}}],
    [{"live": {"layout": "2 dong Nhieu dong"}}],
    [{"live": {"layout": "Nhieu"}}],
    [{"live": {"layout": "2 dòng"}}],
    [{"live": {"layout": 5}}],
    [{"live": {"layout": None}}],
    [{"live": {"rows": 5}}],
    [{"live": {"rows": "ab"}}],
    [{"live": {"rows": [1]}}],
    [{"live": {"rows": [None]}}],
    [{"live": {"rows": {"sensor": "x"}}}],
    [{"live": {"rows": {"sensor": "x", "k": "[Tu doc] y"}}}],
    [{"gpu": {}}],
    [{"gpu": {"temp_led": {"source": "[Tong hop] RAM nong nhat (SPD Hub)"}}}],
    [{"gpu": {"temp_led": {"source": "[Co ban] x", "extra": 1}}}],
    [{"gpu": {"temp_led": {"source": None}}}],
    [{"gpu": {"temp_led": 5}}],
    [{"gpu": {"rgb_mode": "Theo nhiet do"}}],
    [{"gpu": {"rgb_mode": "Theo nhiệt độ"}}],
    [{"gpu": {"rgb_mode": ["Theo nhiet do"]}}],
    [{"gpu": {"rgb_mode": {"m": 1}}}],
    [{"gpu": {"rgb_zones": [{"mode": "Theo nhiet do"}, {"mode": "Static"}, {"mode": ["x"]}]}}],
    [{"gpu": {"rgb_zones": [{"mode": "Theo nhiet do"}, {"mode": ["x"]}]}}],
    [{"gpu": {"rgb_zones": [1]}}],
    [{"gpu": {"rgb_zones": {"a": {"mode": "Theo nhiet do"}}}}],
    [{"gpu": {"rgb_zones": None}}],
    [{"gpu": {"rgb_zones": 5}}],
    [{"gpu": None}],
    [{"gpu": 0}],
    [{"gpu": 5}],
    [{"gpu": []}],
    [{"gpu": "gpu"}],
    [{"live": None}],
    [{"live": 5}],
    [[]],
    [None],
]
MIGRATE_FIXED = [x[0] for x in MIGRATE_FIXED]

# ============================================== config: load/save ==========


def cfg_load_text(text):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    try:
        with FakeEnv({"APPDATA": td}):
            if text is not None:
                _write_config(td, text)
            with contextlib.redirect_stderr(io.StringIO()):
                return RL.load_config()
    finally:
        shutil.rmtree(td, ignore_errors=True)


def cfg_save_text(cfg):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    try:
        with FakeEnv({"APPDATA": td}):
            RL.save_config(cfg)
            data = _read_config(td)
            return data
    finally:
        shutil.rmtree(td, ignore_errors=True)


def cfg_load_save_text(text):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    try:
        with FakeEnv({"APPDATA": td}):
            if text is not None:
                _write_config(td, text)
            with contextlib.redirect_stderr(io.StringIO()):
                cfg = RL.load_config()
            RL.save_config(cfg)
            return _read_config(td)
    finally:
        shutil.rmtree(td, ignore_errors=True)


def _legacy_text(rng):
    cfg = {
        "pid": 7571,
        "mode": rng.choice([0, 1, 2, 3, 4]),
        "brightness": rng.choice([0, 50, 80, 100]),
        "live": {
            "source": rng.choice(["lhm", "hwinfo", "basic", "fake"]),
            "cpu_interval": rng.choice([1.0, 2, 0.5]),
            "layout": rng.choice(["2 dong", "Nhieu dong", "2 dòng"]),
            "rows": [
                {"label": "CPU", "sensor": "[Tong hop] CPU Package (Tctl/Tdie)", "fmt": "{:.0f}"},
                {"label": "RAM", "sensor": "[Tong hop] RAM nong nhat (SPD Hub)", "fmt": "{:.1f}"},
            ],
        },
        "gpu": {
            "rgb_mode": "Theo nhiet do",
            "rgb_zones": [{"mode": "Theo nhiet do"}, {"mode": "Static"}],
            "temp_led": {"source": "[Tu doc] sensor"},
        },
        "unknown_legacy": {"keep": [1, 2, 3]},
    }
    if rng.random() < 0.5:
        cfg["slideshow"] = {"paths": ["fake1.png", "fake2.png"], "fps": 5}
    if rng.random() < 0.5:
        cfg["rig_auto"] = rng.choice([True, False, 1, 0, "x"])
    return cfg


def gen_load_text(rng):
    r = rng.random()
    if r < 0.25:
        return rng.choice(
            ["", " ", "{", "not json", "{'a': 1}", '{"a": 1,}', "\ufeff{}",
             "[]", "null", '"text"', "5", "true", "{}", "\n\n", "{\"a\": }"]
        )
    if r < 0.55:
        cfg = copy.deepcopy(RL.DEFAULT_CONFIG)
        if rng.random() < 0.7:
            cfg["brightness"] = rng.choice([55, 0, 100, None, "80", 55.5])
        if rng.random() < 0.6:
            cfg["live"] = rng.choice(
                [{"rows": [{"sensor": "[Tu doc] z"}]}, {"layout": "Nhieu dong"},
                 {"rows": [], "source": "hwinfo"}, {"layout": "2 dong"}]
            )
        if rng.random() < 0.5:
            cfg["image"] = rng.choice(
                [{"path": "fake.png"}, {"fit": "contain", "rotate": 90},
                 {"slot": 3, "path": ""}]
            )
        if rng.random() < 0.5:
            cfg["gpu"] = rng.choice(
                [{"rgb_mode": "Theo nhiet do"}, {"temp_led": {"source": "[Co ban] x"}},
                 {"rgb_zones": [{"mode": "Theo nhiet do"}]}, {"fake_key": 1},
                 None]
            )
        if rng.random() < 0.4:
            cfg["unknown_key"] = rand_json(rng, 1)
        return json.dumps(cfg, ensure_ascii=False)
    if r < 0.78:
        return json.dumps(_legacy_text(rng), ensure_ascii=False)
    cfg = {}
    for _ in range(rng.randrange(0, 4)):
        cfg[rng.choice(["live", "gpu", "image", "a", "zz", "đ"])] = rand_json(rng, 0)
    return json.dumps(cfg, ensure_ascii=False)


LOAD_TEXT_FIXED = [
    [None],
    [""],
    [" "],
    ["{}"],
    ["[]"],
    ["null"],
    ["5"],
    ['"text"'],
    ["true"],
    ["{"],
    ["not json"],
    ["{'a': 1}"],
    ['{"a": 1,}'],
    ["\ufeff{}"],
    ["\ufeff{\"a\": 1}"],
    [json.dumps(RL.DEFAULT_CONFIG, ensure_ascii=False)],
    [json.dumps({"brightness": 55}, ensure_ascii=False)],
    [json.dumps({"image": {"path": "fake.png"}}, ensure_ascii=False)],
    [json.dumps({"slideshow": {"paths": ["a.png"]}}, ensure_ascii=False)],
    [json.dumps({"zz_unknown": {"x": 1}, "aaa": [1, 2]}, ensure_ascii=False)],
    [json.dumps({"live": {"rows": [{"sensor": "[Tong hop] CPU Package (Tctl/Tdie)"}],
                           "layout": "2 dong"}}, ensure_ascii=False)],
    [json.dumps({"live": {"rows": [{"label": "X"}]}}, ensure_ascii=False)],
    [json.dumps({"gpu": {"rgb_mode": "Theo nhiet do"}}, ensure_ascii=False)],
    [json.dumps({"gpu": {"temp_led": {"source": "[Tu doc] z"}}}, ensure_ascii=False)],
    [json.dumps({"gpu": None}, ensure_ascii=False)],
    [json.dumps({"live": None}, ensure_ascii=False)],
    [json.dumps({"live": 5}, ensure_ascii=False)],
    [json.dumps({"live": {"rows": "ab"}}, ensure_ascii=False)],
    [json.dumps({"live": {"rows": [1]}}, ensure_ascii=False)],
    [json.dumps({"gpu": {"rgb_mode": ["Theo nhiet do"]}}, ensure_ascii=False)],
    [json.dumps({"gpu": {"rgb_zones": [{"mode": ["x"]}]}}, ensure_ascii=False)],
    [json.dumps({"brightness": 10, "brightness_2": 20}, ensure_ascii=False)],
    ['{"brightness": 10, "brightness": 20}'],
    [json.dumps({"cpu_interval": 2, "x": 1.5, "y": 1e16, "z": -0.0}, ensure_ascii=False)],
    [json.dumps({"txt": "Tiếng Việt 😀 \\ \" \n \t"}, ensure_ascii=False)],
    [json.dumps({"": "empty key", "a b": "spaced key"}, ensure_ascii=False)],
    ["{\"a\": 1}\r\n"],
    [json.dumps({"live": {"rows": [{"sensor": "[Tong hop] CPU Package (Tctl/Tdie)",
                                     "label": "Điện"}]}}, ensure_ascii=False)],
]
LOAD_TEXT_FIXED = [x[0] for x in LOAD_TEXT_FIXED]

SAVE_FIXED = [
    [{}],
    [{"a": 1}],
    [{"a": 1.0}],
    [{"a": NAN}],
    [{"a": INF}],
    [{"a": NINF}],
    [{"a": -0.0}],
    [{"x": FLOAT_EDGES}],
    [{"esc": "a\"b\\c\n\t\r\b\f\x00\x1f\x7f/<>"}],
    [{"uni": "Tiếng Việt 😀 \u2028 \u00a0"}],
    [{"nested": {"z": [1, 2.0, True, False, None, {"k": "v"}], "a": []}}],
    [[1, "x", 2.0]],
    ["str"],
    [5],
    [1.5],
    [None],
    [True],
    [False],
    [{"key order": {"b": 1, "a": 2}, "c": {"z": 1, "y": 2}}],
    [{"": "empty key"}],
    [{"a": [{}], "b": [[]], "c": {}}],
    [{"int_vs_float": [1, 1.0, 0, 0.0, -0, -0.0]}],
    [{"s": "line1\nline2"}],
    [{"nums": [1e15, 1e16, 1e17, 1e-4, 1e-5, 1e-6]}],
]
SAVE_FIXED = [x[0] for x in SAVE_FIXED]


def gen_save_cfg(rng):
    r = rng.random()
    if r < 0.12:
        return rng.choice(["str", 5, 1.5, None, True, False, [], {}])
    if r < 0.22:
        return [rand_json(rng, 1, True) for _ in range(rng.randrange(0, 5))]
    return {rand_str(rng) or "k": rand_json(rng, 0, True) for _ in range(rng.randrange(0, 6))}


# ============================================== config: ensure_gpu ========


def gen_gpu_cfg(rng):
    cfg = {}
    if rng.random() < 0.08:
        return rng.choice([[], None, 5, "x"])
    if rng.random() < 0.85:
        if rng.random() < 0.08:
            cfg["gpu"] = rng.choice([None, [], 5, "gpu", 0, False])
        else:
            g = {}
            if rng.random() < 0.6:
                g["lcd_mode"] = rng.choice([0, 1, 2, "x", None])
            if rng.random() < 0.5:
                g["image"] = rng.choice(["", "fake.png", 5, None])
            if rng.random() < 0.5:
                g["rgb_mode"] = rng.choice(["Static", "Breathing", "Theo nhiệt độ", None, 5])
            if rng.random() < 0.6:
                g["rgb_colors"] = rng.choice(
                    [["#ff0000", "#00ff00"], [], "abc", {"a": 1}, 5, None]
                )
            if rng.random() < 0.5:
                g["rgb_speed"] = rng.choice([0, 3, 5, "x", None])
            if rng.random() < 0.5:
                g["rgb_brightness"] = rng.choice([0, 10, 100, "x", None])
            if rng.random() < 0.5:
                g["temp_led"] = rng.choice(
                    [{"source": "gpu"}, {"t_low": 30, "fake": 1}, {}, None, 5, []]
                )
            if rng.random() < 0.55:
                kind = rng.randrange(4)
                if kind == 0:
                    g["rgb_zones"] = rng.choice([[], [{}], [{}] * 3, [{}] * 6])
                elif kind == 1:
                    g["rgb_zones"] = [
                        {"mode": rng.choice(["Static", None]), "off": rng.choice([True, False])}
                        for _ in range(5)
                    ]
                elif kind == 2:
                    g["rgb_zones"] = rng.choice([5, "x", {"a": 1}, "abcde", None, 0])
                else:
                    zones = [{"mode": rng.choice(["Static", "Theo nhiệt độ"]), "colors": ["#111111"]}
                             for _ in range(rng.choice([4, 5, 6]))]
                    g["rgb_zones"] = zones
            if rng.random() < 0.45:
                g["rgb_sync"] = rng.choice([True, False, 0, 1, "x", None])
            if rng.random() < 0.5:
                g["rgb_zone_map"] = rng.choice(
                    [[[1], [2], [0], [3], [5]], [[1]], [], "x", 5, None, {"a": 1},
                     [[9], [8], [7], [6], [4]]]
                )
            if rng.random() < 0.25:
                g["unknown_fake"] = rand_json(rng, 1)
            cfg["gpu"] = g
    if rng.random() < 0.2:
        cfg["other"] = rng.choice([1, "x", None])
    return cfg


GPU_FIXED = [
    [{}],
    [{"gpu": {}}],
    [{"gpu": {"lcd_mode": 2, "image": "fake.png", "unknown": 1}}],
    [{"gpu": {"temp_led": {"source": "cpu"}}}],
    [{"gpu": {"temp_led": {}}}],
    [{"gpu": {"temp_led": {"t_low": 30, "unknown": 1}}}],
    [{"gpu": {"rgb_colors": ["#111111"]}}],
    [{"gpu": {"rgb_colors": ["#111111", "#222222"], "rgb_mode": "Breathing"}}],
    [{"gpu": {"rgb_zones": [{}] * 5}}],
    [{"gpu": {"rgb_zones": [{"mode": "Static"}] * 5}}],
    [{"gpu": {"rgb_zones": [{"colors": ["#ffffff"]}] * 5, "rgb_colors": ["#000000"]}}],
    [{"gpu": {"rgb_zones": [{}] * 3}}],
    [{"gpu": {"rgb_zones": [{}] * 6}}],
    [{"gpu": {"rgb_zones": []}}],
    [{"gpu": {"rgb_zones": 5}}],
    [{"gpu": {"rgb_zones": "abcde"}}],
    [{"gpu": {"rgb_zones": {"a": 1}}}],
    [{"gpu": {"rgb_zones": [1] * 5}}],
    [{"gpu": {"rgb_colors": "abc"}}],
    [{"gpu": {"rgb_colors": 5}}],
    [{"gpu": {"rgb_colors": {"a": 1}}}],
    [{"gpu": {"rgb_zone_map": [[9], [8], [7], [6], [4]]}}],
    [{"gpu": {"rgb_zone_map": [[1]]}}],
    [{"gpu": {"rgb_zone_map": "x"}}],
    [{"gpu": {"rgb_zone_map": 5}}],
    [{"gpu": {"rgb_sync": False}}],
    [{"gpu": {"rgb_sync": None}}],
    [{"gpu": None}],
    [{"gpu": 5}],
    [{"gpu": []}],
    [{"gpu": "gpu"}],
    [{"gpu": 0}],
    [{"gpu": False}],
    [[]],
    [None],
    [5],
    ["x"],
]
GPU_FIXED = [x[0] for x in GPU_FIXED]

# ============================================== config: ensure_ssd ========


def gen_ssd_cfg(rng):
    cfg = {}
    if rng.random() < 0.9:
        if rng.random() < 0.08:
            cfg["ssd"] = rng.choice([None, [], "ssd", 5])
        else:
            s = {}
            if rng.random() < 0.82:
                s["alert_on"] = rng.choice(
                    [None, False, True, 0, 1, -1, 2, "0", "", "x", [], [0], {}, {"a": 1}, 0.0, 1.5]
                )
            if rng.random() < 0.86:
                s["alert_c"] = rng.choice(
                    [70, 40, 95, 39, 96, 200, -5, 0, 39.9, 40.0, 94.9, 95.9, True, False,
                     None, "", "70", " 71 ", "7_0", "abc", "70.0", [], {}, "40", "95",
                     "96", "-1", NAN, INF, NINF, 70.0, 70.5, -0.5]
                )
            if rng.random() < 0.82:
                s["sel"] = rng.choice(
                    ["disk0", "", None, 0, 1, 0.0, 1.5, True, False, [1, 2], {"a": 1}, "  x  ",
                     "nvme0", "Điện"]
                )
            if rng.random() < 0.3:
                s["extra"] = rand_json(rng, 2)
            cfg["ssd"] = s
    else:
        cfg["ssd"] = {}
    if rng.random() < 0.2:
        cfg["other"] = 1
    return cfg


SSD_FIXED = [
    [{}],
    [{"ssd": {}}],
    [{"ssd": {"alert_c": 70}}],
    [{"ssd": {"alert_c": 40}}],
    [{"ssd": {"alert_c": 95}}],
    [{"ssd": {"alert_c": 39}}],
    [{"ssd": {"alert_c": 96}}],
    [{"ssd": {"alert_c": 200}}],
    [{"ssd": {"alert_c": -5}}],
    [{"ssd": {"alert_c": 39.9}}],
    [{"ssd": {"alert_c": 40.0}}],
    [{"ssd": {"alert_c": 94.9}}],
    [{"ssd": {"alert_c": 95.9}}],
    [{"ssd": {"alert_c": True}}],
    [{"ssd": {"alert_c": False}}],
    [{"ssd": {"alert_c": None}}],
    [{"ssd": {"alert_c": ""}}],
    [{"ssd": {"alert_c": "70"}}],
    [{"ssd": {"alert_c": " 71 "}}],
    [{"ssd": {"alert_c": "7_0"}}],
    [{"ssd": {"alert_c": "abc"}}],
    [{"ssd": {"alert_c": "70.0"}}],
    [{"ssd": {"alert_c": []}}],
    [{"ssd": {"alert_c": {}}}],
    [{"ssd": {"alert_c": NAN}}],
    [{"ssd": {"alert_c": INF}}],
    [{"ssd": {"alert_c": NINF}}],
    [{"ssd": {"alert_on": None}}],
    [{"ssd": {"alert_on": "0"}}],
    [{"ssd": {"alert_on": []}}],
    [{"ssd": {"alert_on": {"a": 1}}}],
    [{"ssd": {"alert_on": 0.0}}],
    [{"ssd": {"sel": ""}}],
    [{"ssd": {"sel": None}}],
    [{"ssd": {"sel": 0}}],
    [{"ssd": {"sel": 1.5}}],
    [{"ssd": {"sel": [1, 2]}}],
    [{"ssd": {"sel": {"a": 1}}}],
    [{"ssd": {"sel": True}}],
    [{"ssd": None}],
    [{"ssd": 5}],
    [[]],
]
SSD_FIXED = [x[0] for x in SSD_FIXED]

# ============================================== config: rig/board/ota ======


def cfg_load_rig_text(text):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    old = astryx_api.ASSET_DIR
    try:
        astryx_api.ASSET_DIR = td
        if text is not None:
            with open(os.path.join(td, "rig.json"), "w", encoding="utf-8", newline="") as f:
                f.write(text)
        return astryx_api._load_rig()
    finally:
        astryx_api.ASSET_DIR = old
        shutil.rmtree(td, ignore_errors=True)


def cfg_load_board_text(text):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    old = astryx_api.ASSET_DIR
    try:
        astryx_api.ASSET_DIR = td
        if text is not None:
            with open(os.path.join(td, "board_glacial.json"), "w", encoding="utf-8", newline="") as f:
                f.write(text)
        return astryx_api._load_board_meta()
    finally:
        astryx_api.ASSET_DIR = old
        shutil.rmtree(td, ignore_errors=True)


RIG_TEXTS = [
    None,
    "",
    "null",
    "[]",
    "{}",
    "5",
    '"x"',
    "{bad",
    "{'title': 'x'}",
    '{"title": "Fake rig", "subtitle": "Fake sub", "items": [["CPU", "Fake CPU", "1"]], "badges": ["fake"]}',
    '{"badges": ["b"], "items": [], "title": "Fake", "extra_key": {"x": 1}}',
    '{"title": "Điện 😀", "items": [["CPU", "Fake", "16C / 32T"]]}',
    '{"a": 1.5, "b": [1, 2.0, null, true]}',
    '{"title": "", "subtitle": "", "items": [], "badges": []}',
    '{"title": 5, "subtitle": null, "items": "x", "badges": {}}',
]
BOARD_TEXTS = [
    None,
    "",
    "null",
    "[]",
    "{}",
    "5",
    '"x"',
    "{bad",
    '{"quad": [[1.5, 2.5], [3.5, 4.5]], "size": [10, 20]}',
    '{"size": [637, 707], "quad": [[19.53, 74.0], [167.47, 74.0], [167.47, 337.0], [19.53, 337.0]]}',
    '{"quad": [], "size": [0, 0], "extra": {"k": "v"}}',
    '{"quad": [[1, 2]], "size": [1.0, 2.0]}',
    '{"a": 1.5, "b": [1, 2.0, null, true]}',
]


def gen_rig_text(rng):
    r = rng.random()
    if r < 0.25:
        return rng.choice([None, "", "null", "[]", "{}", "5", "{bad"])
    if r < 0.6:
        cfg = {
            "title": rng.choice(["Fake rig", "", "Điện 😀", 5]),
            "subtitle": rng.choice(["Fake sub", "", None]),
            "items": [[rng.choice(["CPU", "GPU"]), rng.choice(["Fake", ""]), rng.choice(["1", ""])]
                      for _ in range(rng.randrange(0, 3))],
            "badges": [rand_str(rng) for _ in range(rng.randrange(0, 3))],
        }
        if rng.random() < 0.3:
            cfg["extra"] = rand_json(rng, 1)
        return json.dumps(cfg, ensure_ascii=False)
    return json.dumps(rand_json(rng, 0), ensure_ascii=False)


def gen_board_text(rng):
    r = rng.random()
    if r < 0.25:
        return rng.choice([None, "", "null", "[]", "{}", "5", "{bad"])
    if r < 0.6:
        cfg = {
            "quad": [[round(rng.uniform(-10, 900), 2), round(rng.uniform(-10, 900), 2)]
                     for _ in range(rng.randrange(0, 5))],
            "size": rng.choice([[637, 707], [0, 0], [1280, 720], ["a", "b"]]),
        }
        if rng.random() < 0.3:
            cfg["extra"] = rand_json(rng, 1)
        return json.dumps(cfg, ensure_ascii=False)
    return json.dumps(rand_json(rng, 0), ensure_ascii=False)


FILL_RIG_FIXED = [
    [{}],
    [{"rig_auto": True}],
    [{"rig_auto": False}],
    [{"rig_auto": 0}],
    [{"rig_auto": 1}],
    [{"rig_auto": -1}],
    [{"rig_auto": 2}],
    [{"rig_auto": "x"}],
    [{"rig_auto": ""}],
    [{"rig_auto": "0"}],
    [{"rig_auto": None}],
    [{"rig_auto": []}],
    [{"rig_auto": [0]}],
    [{"rig_auto": {}}],
    [{"rig_auto": {"a": 1}}],
    [{"rig_auto": 0.0}],
    [{"rig_auto": -0.0}],
    [{"rig_auto": 1.5}],
    [{"rig_auto": True, "x": 1}],
    [{"rig_auto": 5, "x": "y"}],
    [[]],
    [None],
    [5],
    ["x"],
]
FILL_RIG_FIXED = [x[0] for x in FILL_RIG_FIXED]


def gen_fill_rig_cfg(rng):
    cfg = {}
    for k in rng.sample(["x", "brightness", "live", "gpu", "zz"], rng.randrange(0, 3)):
        cfg[k] = rand_json(rng, 1)
    if rng.random() < 0.7:
        cfg["rig_auto"] = rng.choice([None, True, False, 0, 1, -1, 2, "x", "", "false", [], {}, [0], 0.0])
    return cfg


def gen_ota_cfg(rng):
    cfg = {}
    if rng.random() < 0.88:
        if rng.random() < 0.12:
            cfg["update"] = rng.choice([None, [], "x", 5, []])
        else:
            u = {}
            if rng.random() < 0.85:
                u["auto_check"] = rng.choice([True, False, None, 0, 1, "true", "", [], {}, 1.5])
            if rng.random() < 0.85:
                u["skip_version"] = rng.choice(
                    ["", "v1.2.3", "V2", " 3.4 ", "vv1", 5, None, ["1"], "1.2.3-rc1", " v "]
                )
            if rng.random() < 0.85:
                u["last_check"] = rng.choice(
                    [0, 5, 7, -3, 1.9, True, False, None, "", "7", " 8 ", "9.5", "abc",
                     [], {}, "0", "-2", "1_000", "1e3"]
                )
            if rng.random() < 0.7:
                u["notified_version"] = rng.choice(["", "v1.0", "1.0", 5, None, ["x"], "  v2 "])
            if rng.random() < 0.3:
                u["extra_fake"] = rand_json(rng, 2)
            cfg["update"] = u
    if rng.random() < 0.3:
        cfg["other"] = 1
    return cfg


OTA_FIXED = [
    [{}],
    [{"update": {}}],
    [{"update": None}],
    [{"update": []}],
    [{"update": "x"}],
    [{"update": 5}],
    [{"update": {"auto_check": True}}],
    [{"update": {"auto_check": False}}],
    [{"update": {"auto_check": None}}],
    [{"update": {"auto_check": 0}}],
    [{"update": {"auto_check": "x"}}],
    [{"update": {"skip_version": "v1.2"}}],
    [{"update": {"skip_version": "V2"}}],
    [{"update": {"skip_version": " 3.4 "}}],
    [{"update": {"skip_version": "vv1"}}],
    [{"update": {"skip_version": 5}}],
    [{"update": {"skip_version": None}}],
    [{"update": {"skip_version": []}}],
    [{"update": {"last_check": 0}}],
    [{"update": {"last_check": 5}}],
    [{"update": {"last_check": " 8 "}}],
    [{"update": {"last_check": "9.5"}}],
    [{"update": {"last_check": None}}],
    [{"update": {"last_check": ""}}],
    [{"update": {"last_check": -3}}],
    [{"update": {"last_check": True}}],
    [{"update": {"last_check": 1.9}}],
    [{"update": {"last_check": "abc"}}],
    [{"update": {"last_check": []}}],
    [{"update": {"last_check": {}}}],
    [{"update": {"last_check": "1_000"}}],
    [{"update": {"notified_version": "1.0"}}],
    [{"update": {"notified_version": "v1.0"}}],
    [{"update": {"notified_version": 5}}],
    [{"update": {"notified_version": None}}],
    [{"update": {"notified_version": ["x"]}}],
    [{"update": {"notified_version": "  v2 "}}],
    [{"update": {"extra": 1, "auto_check": False}}],
    [[]],
]
OTA_FIXED = [x[0] for x in OTA_FIXED]


# ============================================== config: init_cfg ===========


def gen_small_turzx(rng):
    layouts = {}
    names = ["a", "b", "main", "only", "lay1", "x"]
    rng.shuffle(names)
    n = rng.randrange(1, 3)
    for nm in names[:n]:
        lay = {
            "name": rng.choice(["Fake layout", "", "Bố cục", None, 5]),
            "orient": rng.choice(["landscape", "portrait", "bad", None]),
            "background": rng.choice(
                [{"type": "color", "value": "#05070c"}, {"type": "video"},
                 {"type": "image", "value": "x.png", "fit": "contain"},
                 {"type": "gif", "value": ""}, {}]
            ),
            "widgets": [],
        }
        if rng.random() < 0.5:
            lay["widgets"].append(
                {"type": "text", "x": 1, "y": 2, "w": 100, "h": 20, "props": {"text": "Fake", "size": 12}}
            )
        if rng.random() < 0.3:
            lay["edited"] = True
        if rng.random() < 0.1:
            lay["template"] = "toigian"
        if rng.random() < 0.2:
            lay["rev"] = rng.choice([1, 3, "3"])
        layouts[nm] = lay
    t = {"layouts": layouts, "active": rng.choice(list(layouts) + ["missing", "", None])}
    if rng.random() < 0.5:
        t["enabled"] = rng.choice([True, False, 0, 1, "x", None, []])
    if rng.random() < 0.6:
        t["brightness"] = rng.choice([80, 0, 100, 120, -5, "50", " 60 ", 55.9, True, False, None, "abc"])
    if rng.random() < 0.5:
        t["rotate"] = rng.choice([0, 90, 180, 270, 360, 450, -90, -270, "90", "abc", 45, True])
    if rng.random() < 0.5:
        t["fps"] = rng.choice([1, 2, 5, 10, 11, 0, -1, 2.5, 3.5, "4", " 6 ", "abc", None, True])
    if rng.random() < 0.4:
        t["quota_state"] = rng.choice(["", "ok", None, 0, 5, True, ["x"], {"a": 1}])
    if rng.random() < 0.2:
        t["extra"] = rand_json(rng, 1)
    return t


def gen_init_cfg(rng):
    cfg = {}
    for k in rng.sample(["z_unknown"], rng.randrange(0, 2)):
        cfg[k] = rand_json(rng, 1)
    if rng.random() < 0.4:
        cfg["ui_theme"] = rng.choice(["system", "light", "dark", "bad", None, 5])
    if rng.random() < 0.5:
        cfg["ui_skin"] = rng.choice(["rog", "glacial", "astral", "classic", "bad", "", None, 5])
    if rng.random() < 0.6:
        cfg["rig_auto"] = rng.choice([True, False, 0, 1, "x"])
    if rng.random() < 0.4:
        cfg["mb_led"] = rng.choice(
            [{}, {"sel": "g1"}, {"all": {"mode": "Static", "color": "#00e5ff"}, "sync": True},
             {"sel": "port_1", "ports": {"g1": {"leds": 12}}}]
        )
    if rng.random() < 0.4:
        cfg["mb_fan"] = rng.choice(
            [{}, {"sel": "1"}, {"channels": {"0": {"mode": "curve", "pump": True}}},
             {"hide_zero": False, "restore_on_exit": False}]
        )
    if rng.random() < 0.4:
        cfg["ram_led"] = rng.choice(
            [{}, {"enabled": False}, {"effect": "static", "color": "#112233"}]
        )
    if rng.random() < 0.6:
        cfg["gpu"] = rng.choice(
            [{}, {"lcd_mode": 2, "image": "fake.png"},
             {"rgb_mode": "Static", "rgb_colors": ["#111111"]},
             {"temp_led": {"source": "cpu"}},
             {"rgb_zones": [{}] * 5}, {"fake_extra": 1}]
        )
    if rng.random() < 0.6:
        cfg["ssd"] = rng.choice(
            [{}, {"alert_c": 80}, {"alert_on": True, "sel": "nvme0"},
             {"alert_c": "bad"}, {"alert_c": 200}]
        )
    if rng.random() < 0.5:
        cfg["water"] = rng.choice(
            [{}, {"source": "auto"}, {"alarm_temp": 45.5, "alarm_pressure_mbar": 100},
             {"alarm_temp": None}, {"alarm_temp": "bad"}, {"source": " hwinfo "}]
        )
    cfg["turzx"] = gen_small_turzx(rng)
    if rng.random() < 0.5:
        cfg["update"] = rng.choice(
            [{}, {"auto_check": False}, {"skip_version": "v1.2"}, {"last_check": "bad"},
             None, []]
        )
    if rng.random() < 0.25:
        cfg["brightness"] = rng.choice([80, 55, None, "x"])
    return cfg


INIT_FIXED = [
    [{}],
    [{"ui_theme": "light", "ui_skin": "astral", "turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"ui_theme": "dark", "ui_skin": "bad", "turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"ui_skin": "glacial", "rig_auto": False, "turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"ui_skin": "classic", "rig_auto": 0, "turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"ui_skin": "rog", "rig_auto": "x", "turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"gpu": 5}],
    [{"ssd": 5}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "missing"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "b",
                "enabled": False, "brightness": 120, "rotate": -90, "fps": 99}}],
    [{"turzx": {"layouts": {"a": {"name": "Fake", "template": "toigian", "rev": 1}}},
      "gpu": {"rgb_mode": "Static", "rgb_colors": ["#111111"]},
      "ssd": {"alert_c": 50}, "update": {"auto_check": False}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, edited=True)}, "active": "a"},
      "water": {"source": "hwinfo", "alarm_temp": 50},
      "mb_fan": {"channels": {"0": {"mode": "fixed", "fixed": 80}}},
      "mb_led": {"all": {"mode": "Breathing", "color": "#00e5ff"}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}, "ui_skin": "astral",
      "rig_auto": True, "gpu": {"temp_led": {"source": "cpu"}}, "ssd": {"sel": "disk0"},
      "update": {"skip_version": "v9.9"}, "ram_led": {"enabled": True}}],
    [[]],
    [None],
]
INIT_FIXED = [x[0] for x in INIT_FIXED]

# ============================================== config: Store ==============


def _fake_ctrl(cfg, applied, override_save=True):
    c = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
    c.cfg = cfg
    c.applied = applied
    c._lock = threading.RLock()
    c._logs = collections.deque(maxlen=160)
    if override_save:
        c._save_cfg = lambda: None
    return c


def cfg_store_commit(cfg, applied, what):
    c = _fake_ctrl(cfg, applied)
    c._commit(what)
    return {"cfg": c.cfg, "applied": c.applied}


def cfg_store_persisted(cfg, applied):
    c = _fake_ctrl(cfg, applied)
    return c._persisted_cfg()


def cfg_store_flow(cfg, applied, what_list):
    td = tempfile.mkdtemp(prefix="astryx_cfg_")
    old_log = astryx_api.LOG_FILE
    astryx_api.LOG_FILE = None
    try:
        with FakeEnv({"APPDATA": td}):
            c = _fake_ctrl(cfg, applied, override_save=False)
            for w in what_list:
                c._commit(w)
            c._save_cfg()
            return {"cfg": c.cfg, "applied": c.applied, "file": _read_config(td)}
    finally:
        astryx_api.LOG_FILE = old_log
        shutil.rmtree(td, ignore_errors=True)


def _draft_and_applied(rng):
    cfg = {
        "brightness": rng.choice([80, 70, 90]),
        "mode": rng.choice([0, 2]),
        "image": {"path": rng.choice(["", "fake.png"]), "fit": "cover", "rotate": 0,
                  "quality": 90, "slot": 0},
        "live": {"source": "lhm", "rows": [{"label": "CPU", "sensor": "cpu_temp", "fmt": "{:.0f}"}]},
        "mb_led": {"sel": "g1", "all": {"mode": rng.choice(["Static", "Breathing"]),
                                        "color": rng.choice(["#ff0000", "#00ff00"])}},
        "mb_fan": {"sel": "0", "channels": {"0": {"mode": rng.choice(["bios", "fixed", "curve"]),
                                                 "fixed": rng.choice([30, 60])}}},
        "ssd": {"alert_c": rng.choice([60, 70, 80]), "alert_on": rng.choice([True, False]),
                "sel": rng.choice(["", "disk0"])},
        "ram_led": {"enabled": rng.choice([True, False]), "effect": rng.choice(["static", "off"])},
        "turzx": {"enabled": rng.choice([True, False]), "brightness": rng.choice([50, 80]),
                  "layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"},
        "water": {"source": rng.choice(["auto", "hwinfo"]), "alarm_temp": rng.choice([40.0, 45.0])},
        "gpu": {
            "lcd_mode": rng.choice([0, 2]),
            "image": rng.choice(["", "fake_gpu.png"]),
            "fit": "cover",
            "rgb_mode": rng.choice(["Static", "Breathing"]),
            "rgb_colors": rng.choice([["#ff0000"], ["#00ff00", "#0000ff"]]),
            "rgb_speed": rng.choice([2, 4]),
            "rgb_brightness": rng.choice([8, 12]),
            "temp_led": {"source": rng.choice(["gpu", "cpu"])},
            "fake_extra": rng.choice([1, "x"]),
        },
        "unknown_top": {"keep": rng.choice([1, [1, 2], "x"])},
    }
    applied = copy.deepcopy(cfg)
    # nhap khac ban da ap dung o vai nhom
    if rng.random() < 0.7:
        cfg["mb_led"] = {"sel": "g2", "all": {"mode": "Rainbow", "color": "#123456"}}
    if rng.random() < 0.7:
        cfg["mb_fan"] = {"sel": "1", "channels": {"1": {"mode": "curve", "fixed": 99}}}
    if rng.random() < 0.7:
        cfg["ssd"] = {"alert_c": 95, "alert_on": True, "sel": "disk9"}
    if rng.random() < 0.7:
        cfg["ram_led"] = {"enabled": False, "effect": "off"}
    if rng.random() < 0.7:
        cfg["turzx"] = {"enabled": False, "brightness": 10, "layouts": {"b": dict(TINY_LAYOUT)},
                        "active": "b"}
    if rng.random() < 0.7:
        cfg["water"] = {"source": "basic", "alarm_temp": 60.0}
    if rng.random() < 0.7:
        cfg["gpu"]["rgb_mode"] = "Rainbow"
        cfg["gpu"]["rgb_colors"] = ["#abcdef"]
        cfg["gpu"]["image"] = "draft_gpu.png"
        cfg["gpu"]["lcd_mode"] = 3
    if rng.random() < 0.5:
        cfg["brightness"] = 42
    if rng.random() < 0.4:
        cfg["rig_auto"] = False
    if rng.random() < 0.3:
        applied.pop(rng.choice(["mb_led", "mb_fan", "ssd", "ram_led", "turzx", "water", "gpu",
                                "unknown_top"]), None)
    return cfg, applied


COMMIT_WHATS = [
    "mb_led", "mb_fan", "ssd", "ram_led", "turzx", "water", "gpu_led", "gpu_lcd",
    "other", "", "gpu", "GPU_LED", "rgb_", "temp_led",
]
COMMIT_FIXED = [
    [{"gpu": {"rgb_mode": "Static", "lcd_mode": 1, "rgb_colors": ["#111111"]}},
     {"gpu": {"lcd_mode": 0}}, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static", "lcd_mode": 1, "rgb_colors": ["#111111"]}},
     {"gpu": {"lcd_mode": 0}}, "gpu_led"],
    [{"gpu": {"rgb_mode": "Static", "rgb_speed": 3, "temp_led": {"source": "gpu"},
              "image": "a"}}, {}, "gpu_led"],
    [{"gpu": {"rgb_mode": "Static", "rgb_speed": 3, "temp_led": {"source": "gpu"},
              "image": "a"}}, {}, "gpu_lcd"],
    [{"mb_led": {"all": {"mode": "Static"}}, "mb_fan": {}, "ssd": {}, "ram_led": {},
      "turzx": {}, "water": {}}, {}, "mb_led"],
    [{"mb_led": {"all": {"mode": "Static"}}, "mb_fan": {}, "ssd": {}, "ram_led": {},
      "turzx": {}, "water": {}}, {}, "water"],
    [{}, {}, "mb_led"],
    [{}, {}, "gpu_led"],
    [{}, {}, "gpu_lcd"],
    [{"other_what": {"a": 1}}, {}, "other"],
    [{"gpu": {"rgb_mode": "Static"}}, {"gpu": {"zz": 1, "lcd_mode": 5}}, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static", "rgb_sync": True, "rgb_zone_map": [[1]],
              "rgb_zones": [], "temp_led": {}, "lcd_mode": 1}}, {}, "gpu_led"],
    [{"gpu": {"rgb_mode": "Static", "rgb_sync": True, "rgb_zone_map": [[1]],
              "rgb_zones": [], "temp_led": {}, "lcd_mode": 1}}, {}, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static", "weird_key": 1}}, {}, "gpu_led"],
    [{"gpu": {"rgb_mode": "Static", "weird_key": 1}}, {}, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static"}}, {"gpu": 5}, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static"}}, {"gpu": []}, "gpu_led"],
    [{"gpu": {"rgb_mode": "Static"}}, 5, "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static"}}, [], "gpu_led"],
    [{"gpu": {"rgb_mode": "Static"}}, "x", "gpu_lcd"],
    [{"gpu": {"rgb_mode": "Static"}}, None, "gpu_lcd"],
    [[], {}, "mb_led"],
    [None, {}, "mb_led"],
    [{"gpu": {"rgb_mode": "Static"}}, {}, 5],
    [{"gpu": {"rgb_mode": "Static"}}, {}, True],
    [{"gpu": {"rgb_mode": "Static"}}, {}, ["gpu_led"]],
    [{"gpu": {"rgb_mode": "Static"}, "mb_led": {"x": 1}}, {"mb_led": {"y": 2}}, "mb_led"],
    [{"gpu": {"rgb_mode": "Static"}}, {"mb_led": {"y": 2}}, "mb_led"],
]

PERSIST_FIXED = [
    [{"brightness": 50, "mb_led": {"a": 1}}, {"mb_led": {"b": 2}}],
    [{"a": 1}, {}],
    [{"a": 1}, {"zz": 2}],
    [{"mb_led": {"draft": 1}}, {"mb_led": {"applied": 1}}],
    [{"gpu": {"rgb_mode": "Draft", "lcd_mode": 9}}, {"gpu": {"rgb_mode": "Applied"}}],
    [{"brightness": 10}, {"mb_led": 1, "mb_fan": 2, "ram_led": 3, "gpu": 4, "ssd": 5,
                          "turzx": 6, "water": 7}],
    [{}, {"mb_led": 1, "mb_fan": 2, "ram_led": 3, "gpu": 4, "ssd": 5, "turzx": 6, "water": 7}],
    [{"mb_led": 1, "mb_fan": 2, "ram_led": 3, "gpu": 4, "ssd": 5, "turzx": 6, "water": 7}, {}],
    [{"mb_led": 1, "mb_fan": 2}, {"mb_led": 3, "mb_fan": 4, "other": 5}],
    [{"gpu": {"draft_extra": 1}}, {"gpu": {"applied_extra": 2}}],
    [{"x": {"k": [1, 2]}}, {"water": {"k": [3, 4]}}],
    [{"unknown_top": {"keep": 1}, "mb_led": {"a": 1}}, {"mb_led": {"b": 2}}],
    [[], {}],
    [None, {}],
    ["x", {}],
    [{"a": 1}, 5],
    [{"a": 1}, "x"],
    [{"a": 1}, []],
    [{"a": 1}, ["gpu"]],
    [{"a": 1}, ["mb_led"]],
    [{"a": 1}, {"gpu": {"rgb_mode": "X"}}],
    [{"gpu": {"rgb_mode": "Draft"}}, {"gpu": {"rgb_mode": "Applied", "zz": 1}}],
]

DEFAULT_WHATS = ["mb_led", "mb_fan", "ssd", "ram_led", "turzx", "water", "gpu_led", "gpu_lcd"]


def gen_store_commit(rng):
    cfg, applied = _draft_and_applied(rng)
    what = rng.choice(COMMIT_WHATS)
    if rng.random() < 0.12:
        what = rng.choice([5, True, None, ["gpu_led"]])
    if rng.random() < 0.1:
        applied = rng.choice([[], 5, "x"])
    return [cfg, applied, what]


def gen_store_persisted(rng):
    if rng.random() < 0.1:
        return [rng.choice([[], None, 5, "x"]), rng.choice([{}, {"mb_led": 1}])]
    cfg, applied = _draft_and_applied(rng)
    if rng.random() < 0.2:
        for k in rng.sample(DEFAULT_WHATS, rng.randrange(0, 3)):
            applied.pop(k, None)
    if rng.random() < 0.15:
        applied = rng.choice([[], 5, "x", ["gpu"], ["mb_led"]])
    return [cfg, applied]


def gen_store_flow(rng):
    cfg, applied = _draft_and_applied(rng)
    n = rng.randrange(0, 4)
    whats = [rng.choice(DEFAULT_WHATS + ["other", "gpu"]) for _ in range(n)]
    if rng.random() < 0.1:
        whats = rng.choice([[], ["mb_led", "mb_led", "gpu_lcd"], ["gpu_led"] * 3])
    return [cfg, applied, whats]


STORE_FLOW_FIXED = [
    [{}, {}, []],
    [{"mb_led": {"d": 1}}, {"mb_led": {"a": 1}}, []],
    [{"mb_led": {"d": 1}}, {"mb_led": {"a": 1}}, ["mb_led"]],
    [{"mb_led": {"d": 1}}, {"mb_led": {"a": 1}}, ["mb_led", "gpu_lcd"]],
    [{"gpu": {"rgb_mode": "Draft", "lcd_mode": 9}, "brightness": 42},
     {"gpu": {"rgb_mode": "Applied", "lcd_mode": 1}, "brightness": 80},
     ["gpu_led", "gpu_lcd", "turzx", "ssd"]],
    [{"unknown_top": {"keep": 1}, "mb_led": {"d": 1}}, {"unknown_top": 2, "mb_led": {"a": 1}},
     ["gpu_lcd"]],
    [{"ssd": {"alert_c": 95}, "mb_fan": {"sel": "1"}}, {"ssd": {"alert_c": 50}}, ["ssd"]],
    [{"ssd": {"alert_c": 95}, "mb_fan": {"sel": "1"}}, {"ssd": {"alert_c": 50}}, []],
    [{"gpu": {"rgb_mode": "Draft"}}, {"gpu": 5}, ["gpu_led"]],
    [{"gpu": {"rgb_mode": "Draft"}}, 5, ["gpu_lcd"]],
    [[], {}, ["mb_led"]],
    [{"gpu": {"rgb_mode": "Draft"}}, {}, 5],
    [{"gpu": {"rgb_mode": "Draft"}}, {}, [5]],
    [{"gpu": {"rgb_mode": "Draft"}}, {}, [None]],
    [{"gpu": {"rgb_mode": "Draft"}}, {}, [""]],
]

# ============================================== turzx: pure helpers ========


def ts_parse_color(value, default=(244, 247, 252, 255)):
    return TS.parse_color(value, default)


def ts_color_rgba(*args):
    return TS._color_rgba(*args)


def ts_is_prism_str(value):
    return TS._is_prism_str(value)


def ts_is_prism(*args):
    return TS._is_prism(*args)


def ts_prism_color_at(*args):
    return TS._prism_color_at(*args)


def ts_to_float(value):
    return TS._to_float(value)


def ts_unit_from(value):
    return TS._unit_from(value)


def ts_source_meta(key):
    return TS.source_meta(key)


def ts_normalize_background(bg):
    return TS._normalize_background(bg)


def ts_normalize_widget(w, fallback_id):
    return TS._normalize_widget(w, fallback_id)


def ts_normalize_layout(layout_id, layout):
    return TS.normalize_layout(layout_id, layout)


def ts_blank_layout(*args):
    return TS._blank_layout(*args)


def ts_fill_cfg(cfg):
    return TS.fill_cfg(cfg)


def ts_new_layout_id(layouts, uuids):
    old = TS.uuid.uuid4
    it = iter(uuids)

    def fake():
        return uuid.UUID(hex=next(it))

    TS.uuid.uuid4 = fake
    try:
        return TS._new_layout_id(layouts)
    finally:
        TS.uuid.uuid4 = old


def _ts_method(cfg, fn_name, *args, uuids=None):
    c = _fake_ctrl(cfg, copy.deepcopy(cfg))
    old = TS.uuid.uuid4
    if uuids is not None:
        it = iter(uuids)

        def fake():
            return uuid.UUID(hex=next(it))

        TS.uuid.uuid4 = fake
    try:
        return getattr(c, fn_name)(*args)
    finally:
        TS.uuid.uuid4 = old


COLOR_VALUES = [
    "#fff", "#FFF", "#a1b2c3", "#a1b2c3d4", "#abcd", "#12345", "#1234567",
    "#gggggg", "#12 345", "#-1-2-3+4", "#a_b_c_d_e_f", "#", "", " ", " red ",
    "RED", "Grey", "transparent", " Transparent ", "blue", "unknown",
    "rgb(1,2,3)", "rgba(1,2,3,0.5)", "rgb( 1 , 2 , 3 )", "rgba(300,-5,20,2)",
    "rgba(1,2,3,50%)", "rgba(1,2,3,1.0)", "rgba(1,2,3,0.999)", "rgba(1,2,3)",
    "rgb(1,2)", "rgb()", "rgb(1,2,3,4,5)", "RGB(10,20,30)", "rgb(1.9,2.9,3.9)",
    "rgb(nan,1,2)", "rgb(inf,1,2)", "rgb(1 2 3)", "rgb(1;2;3)", "rgb(1,2,3)x",
    "rgb(1,2,3,)", "rgb(1,2,3,abc)", " rgb(1,2,3)", "rgba(1,2,3,-1)",
    "rgba(1,2,3,255)", "rgba(1,2,3,256)", "rgba(1,2,3,1.5)", "rgba(1,2,3,1%)",
    "rgba(1,2,3,  0.5  )", "rgba(1,2,3,1_0)", "rgb(+1,-2,3)", "#AbCdEf",
    [255, 0, 128], [1, 2, 3, 4], [1, 2, 3], [1, 2, 3, 4, 5], [256, -1, 300, 999],
    [1.9, 2.1, 3.0, 4.0], ["1", "2", "3"], [True, False, True, False], [1, 2],
    [1, 2, "x"], ["x", 2, 3, 4], 5, 0, None, True, False, {"a": 1}, [], 1.5, "0", -1,
    "white", "black", "green", "gray", "transparent ", "", "   ",
]


def gen_parse_color(rng):
    r = rng.random()
    v = rng.choice(COLOR_VALUES)
    if rng.random() < 0.3:
        return [v, [rng.choice([0, 1, 10, 200, 255]), rng.choice([0, 100, 255]),
                    rng.choice([0, 50, 255]), rng.choice([0, 128, 255])]]
    if rng.random() < 0.15:
        n = rng.randrange(0, 6)
        v = [rng.choice([0, 1, 2, 255, 256, -1, 1.5, "1", "x", True, None]) for _ in range(n)]
        return [v]
    return [v]


PARSE_FIXED = [[v] for v in COLOR_VALUES] + [
    ["#fff", [1, 2, 3, 4]],
    ["bad", [1, 2, 3, 4]],
    ["#fff", [0, 0, 0, 0]],
    [[1, 2, 3, 4], ["not", "int", "list", "but", "ok"]],
    ["red", [9, 8, 7, 6]],
    [[1, 2, 3], [9, 8, 7, 6]],
]

COLOR_RGBA_FIXED = [
    ["#fff"],
    ["#a1b2c3d4"],
    ["red"],
    ["bad"],
    [""],
    [None],
    [5],
    [[1, 2, 3]],
    [[1, 2, 3, 4]],
    ["#abc", "#000"],
    ["bad", "#000"],
    ["#fff", "#zzzzzz"],
    ["#fff", ""],
    ["#fff", None],
    ["#fff", 5],
    ["#fff", "#000", 0],
    ["#fff", "#000", 1],
    ["#fff", "#000", 128],
    ["#fff", "#000", 255],
    ["#fff", "#000", 300],
    ["#fff", "#000", -5],
    ["#fff", "#000", 1.9],
    ["#fff", "#000", 2.5],
    ["#fff", "#000", True],
    ["#fff", "#000", False],
    ["#fff", "#000", " 12 "],
    ["#fff", "#000", "12"],
    ["#fff", "#000", "1_0"],
    ["#fff", "#000", "abc"],
    ["#fff", "#000", "12.0"],
    ["#fff", "#000", [1]],
    ["#fff", "#000", {"a": 1}],
    ["#fff", "#000", None],
    ["#fff", "#000", NAN],
    ["#fff", "#000", INF],
    ["#fff", "#000", NINF],
    ["#fff", "#000", -0.0],
    ["#fff", "#000", ""],
    ["#fff", "#000", "255"],
    [[300, -5, 20, 999], "red", 10],
]


def gen_color_rgba(rng):
    args = [rng.choice(COLOR_VALUES)]
    if rng.random() < 0.5:
        args.append(rng.choice(["#abc", "#f4f7fc", "red", "bad", "", None, 5, "#000000"]))
    if rng.random() < 0.6:
        args.append(rng.choice([0, 1, 128, 255, 300, -5, 1.9, 2.5, True, False, " 12 ",
                                "abc", "12.0", [1], {"a": 1}, None, NAN, INF, -0.0, "1_0"]))
    elif rng.random() < 0.3:
        args.append(None)
    return args


PRISM_STR_FIXED = [
    ["prism"], ["Prism"], [" PRISM "], ["prism\n"], ["not prism"], [""], [None],
    [True], [5], [["prism"]], [{"x": 1}], ["prismx"], ["x prism"], ["pRisM  "],
    ["\tPrism"], ["pris m"], [0], ["0"],
]


def gen_prism_str(rng):
    return [rng.choice(["prism", "PRISM", " Prism ", "x", "", None, 5, True, ["prism"],
                        {"a": 1}, "pr ism", "prism  \t\n"])]


IS_PRISM_FIXED = [
    [{}],
    [{"prism": True}],
    [{"prism": False}],
    [{"prism": 1}],
    [{"prism": 0}],
    [{"prism": "x"}],
    [{"prism": ""}],
    [{"prism": None}],
    [{"prism": []}],
    [{"prism": [0]}],
    [{"prism": {}}],
    [{"color": "prism"}],
    [{"color": " Prism "}],
    [{"color": "prism", "prism": False}],
    [{"color": "prism", "prism": True}],
    [{"color": "#fff"}],
    [{"glow_color": "prism"}],
    [{"glow_color": "prism"}, "glow_color"],
    [{"glow_color": "prism", "color": "#fff"}, "glow_color"],
    [{"color": "prism"}, "color"],
    [{"color": "prism"}, "x"],
    [[]],
    [None],
    [5],
    ["x"],
    [{"color": "prism"}, []],
    [{"color": "prism"}, {}],
    [{"color": "prism"}, None],
    [{"color": "prism"}, 5],
    [{"color": "prism"}, True],
    [{"prism": NAN}],
    [{"prism": 0.0}],
    [{"prism": 0.5}],
    [{"prism": "0"}],
    [{"prism": [[]]}],
]


def gen_is_prism(rng):
    props = {}
    for k in rng.sample(["prism", "color", "glow_color", "other"], rng.randrange(0, 3)):
        props[k] = rng.choice([True, False, 1, 0, "x", "", None, "prism", " Prism ",
                               [], [1], {}, 0.0, 0.5])
    args = [props]
    if rng.random() < 0.3:
        args.append(rng.choice(["color", "glow_color", "x", 5, None, True]))
    if rng.random() < 0.08:
        args[0] = rng.choice([[], None, 5, "x"])
    return args


PRISM_COLOR_FIXED = [
    [-1], [-0.5], [0], [0.25], [0.5], [0.5000001], [0.75], [1], [2],
    [1.0], [0], [True], [False], ["0.3"], [" 0.5 "], ["1e-1"], ["nan"],
    ["inf"], ["-inf"], ["abc"], [""], [None], [[]], [{}], [1 / 3],
    [0.123456789], [0, 0], [0, 128], [0.5, 0], [0.5, 1], [0.5, 255],
    [0.5, 300], [0.5, -5], [0.5, 1.9], [0.5, 2.5], [0.5, "12"],
    [0.5, " 12 "], [0.5, None], [0.5, True], [0.5, False], [0.5, [1]],
    [0.5, "abc"], [0.5, NAN], [0.5, INF], [0.5, -0.0], [1.5, 10],
    [-5, 20], [NAN], [INF], [NINF], [0.5, "1_0"],
]


def gen_prism_color(rng):
    t = rng.choice([-1, -0.5, 0, 1 / 3, 0.25, 0.5, 0.5000001, 0.75, 1, 2, True, False,
                    "0.3", " 0.5 ", "1e-1", "nan", "inf", "-inf", "abc", "", None, [], {},
                    0.123456789])
    if rng.random() < 0.6:
        return [t, rng.choice([0, 1, 128, 255, 300, -5, 1.9, 2.5, "12", " 12 ", None,
                               True, False, [1], "abc", NAN, INF, -0.0])]
    return [t]


TO_FLOAT_FIXED = [
    [5], [5.0], [-0.0], [0.0], [True], [False], [None], ["5"], [" 5 "], ["5%"],
    ["5,5"], ["1\u00a0234"], ["1_000"], ["1_000.5"], ["1__0"], ["nan"], ["inf"],
    ["-inf"], ["1e3"], ["abc"], [""], [" "], ["+5"], ["-5"], [".5"], ["5."],
    ["5.5.5"], ["12%"], [" 12 % "], [[5, "°C"]], [("5", "°C")], [[5]],
    [[5, 6]], [{"value": 7}], [{"value": "7%"}], [{"value": True}],
    [{"value": None}], [{"value": [1, "x"]}], [{"value": {"value": 3}}], [[]], [{}],
    ["0"], [NAN], [INF], [[None, "x"]], [[True, "x"]], [["1", "x", "y"]],
    [{"unit": "°C"}], [["12", 5]], ["-0.0"], ["0.0"], ["  -3.5  "],
    [[5, 6, 7]], [{"value": "-0.0"}], [{"value": "inf"}], ["1,234.5"],
    ["1.234,5"], [" 12\u00a0% "], ["1e"], ["1e+"], ["5_"], ["_5"], ["5__0"],
]


def gen_to_float(rng):
    r = rng.random()
    if r < 0.35:
        return [rand_str(rng)]
    if r < 0.5:
        return [[rand_json(rng, 1), rng.choice(["°C", "%", "", 5])]]
    if r < 0.65:
        return [{"value": rand_json(rng, 1)}]
    if r < 0.75:
        return [{"unit": rand_str(rng)}]
    return [rng.choice(IN_VALUES + [NAN, INF, -0.0, "1e3", "5%"])]


UNIT_FIXED = [
    [{"unit": "°C"}], [{"unit": ""}], [{"unit": None}], [{"unit": 5}],
    [{"unit": True}], [{"unit": [1]}], [{"value": 1}], [{}], [[1, "°C"]],
    [[1, "°C", "x"]], [("1", "MHz")], [[1]], [[1, 2]], ["x"], [5], [None],
    [True], [[]], ["°C"], [{"unit": {"a": 1}}], [{"unit": ["x"]}],
    [{"unit": False}], [{"unit": 0}], [{"unit": 1.5}], [{"unit": "  "}],
    [[1, "°C", 5]], [[1, None]], [{"unit": "MHz", "value": 9}], [NAN], [INF],
]


def gen_unit_from(rng):
    r = rng.random()
    if r < 0.4:
        return [{"unit": rng.choice(["°C", "%", "", None, 5, True, False, 0, 1.5, [1],
                                     {"a": 1}, "  ", "MHz"])}]
    if r < 0.65:
        return [[rng.choice([1, "1"]), rng.choice(["°C", "", "%", None, 5, "MHz", "x"])]]
    if r < 0.8:
        return [rand_json(rng, 1)]
    return [rng.choice(IN_VALUES)]


SOURCE_KEYS = [
    "cpu_temp", "cpu_load", "cpu_power", "cpu_clock", "cpu_clock_max",
    "gpu_temp", "gpu_power", "gpu_vram", "gpu_fan", "ram_temp", "ram_temp_1",
    "ram_load", "ram_used_gb", "ram_total_gb", "fan_0", "fan_6", "fan_7",
    "fan_12_pwm", "fan_x_pwm", "fan_", "fan_0_pwm", "disk_temp", "disk_0_temp",
    "disk_3_temp", "disk__temp", "disk_12_temp_extra", "pump_rpm", "pump_pwm",
    "water_temp", "water_flow", "water_delta", "leak_pressure", "d5_pump",
    "quota_claude", "quota_claude_5h", "quota_claude_tuan",
    "quota_chatgpt", "quota_chatgpt_5h", "quota_chatgpt_tuan",
    "quota_chatgptbiz", "quota_chatgptbiz_5h", "quota_chatgptbiz_tuan",
    "quota_gemini",
    "quota_gemini_5h", "quota_gemini_tuan", "quota_opencode",
    "quota_opencode_5h", "quota_opencode_tuan", "quota_opencode_thang",
    "quota_chatgpt_x", "quota_chatgptbiz_x",
    "quota_foo", "quota_foo_bar", "quota_", "quota__x", "quota_FOO",
    "quota_openCode_5h", "quota_123_456", "quota_đ_x",
    "hwinfo_x", "hwinfo_", "hwinfo_cpu", "unknown", "", "_", "__", "A_B",
    "cpu_temp ", " cpu_temp", "CPU_TEMP", "điện thoại", "ĐẬM", "MiXeD_key",
    5, True, False, None, 0, 1.5, ["a"], {"a": 1}, "0", "x_y_z", "fan_1_pwm_pwm",
    "disk_1_temp", "quota_claude_tuan_2", "hwinfo_x_y",
]


def gen_source_key(rng):
    r = rng.random()
    if r < 0.5:
        return rng.choice(SOURCE_KEYS)
    if r < 0.7:
        return rng.choice(["fan_%d" % rng.randrange(0, 30), "fan_%d_pwm" % rng.randrange(0, 30),
                           "disk_%d_temp" % rng.randrange(0, 30),
                           "quota_%s_%s" % (rng.choice(["claude", "gemini", "opencode", "foo"]),
                                            rng.choice(["5h", "tuan", "thang", "x", ""]))])
    if r < 0.85:
        base = rand_str(rng)
        return rng.choice(["", "quota_", "fan_", "disk_", "hwinfo_"]) + base
    return rand_json(rng, 1)


BG_FIXED = [
    [None], [{}], [[]], ["x"], [5], [True],
    [{"type": "color"}], [{"type": "video"}], [{"type": "image"}], [{"type": "gif"}],
    [{"type": "bogus"}], [{"type": " COLOR "}], [{"type": "Video", "value": ""}],
    [{"type": "video", "value": None}], [{"type": "image", "value": None}],
    [{"type": "gif", "value": None}], [{"type": "color", "value": "   "}],
    [{"type": "color", "value": 0}], [{"type": "color", "value": False}],
    [{"type": "color", "value": []}], [{"type": "color", "value": {}}],
    [{"type": "color", "value": {"a": 1}}],
    [{"type": "color", "value": [1, "x"]}],
    [{"type": "video", "value": "   "}], [{"type": "image", "value": ""}],
    [{"fit": "contain"}], [{"fit": "STRETCH"}], [{"fit": "bad"}], [{"fit": None}],
    [{"fit": 5}], [{"type": "image", "value": "bg/fake.png", "fit": "contain", "extra": 1}],
    [{"value": "#123456"}], [{"value": 5}], [{"value": True}], [{"value": "x"}],
    [{"type": True}], [{"type": 5}], [{"fit": True}], [{"type": "color", "value": "#fff"}],
    [{"type": "video", "value": "fake.h264", "fit": "stretch"}],
]


def gen_bg(rng):
    r = rng.random()
    if r < 0.15:
        return [rand_json(rng, 1)]
    bg = {}
    if rng.random() < 0.9:
        bg["type"] = rng.choice(["color", "image", "gif", "video", "bogus", " COLOR ",
                                 "Video", "", None, 5, True])
    if rng.random() < 0.6:
        bg["value"] = rng.choice(["", "   ", "#05070c", "fake.png", None, 0, False,
                                  True, [], [1], {}, {"a": 1}, 5, "bg_rog.h264"])
    if rng.random() < 0.6:
        bg["fit"] = rng.choice(["cover", "contain", "stretch", "bad", "", None, 5,
                                " CONTain ", "Stretch"])
    if rng.random() < 0.2:
        bg["extra"] = rand_json(rng, 2)
    return [bg]


WIDGET_TYPES_POOL = ["text", "value", "gauge", "bar", "graph", "clock", "image", "rect",
                     "bogus", "TEXT", None, 5, True, ["text"], {"type": "text"}]

NORM_WIDGET_FIXED = [
    [None, "w1"],
    [[], "w1"],
    ["x", "w1"],
    [5, "w1"],
    [True, "w1"],
    [{}, "w1"],
    [{"type": "text"}, "w1"],
    [{"type": "bogus"}, "w1"],
    [{"type": None}, "w1"],
    [{"type": 5}, "w1"],
    [{"type": "text", "id": "t1"}, "w1"],
    [{"type": "text", "id": 0}, "w1"],
    [{"type": "text", "id": ""}, "w1"],
    [{"type": "text", "id": None}, "w1"],
    [{"type": "text", "id": ["a"]}, "w1"],
    [{"type": "text", "x": 1, "y": 2, "w": 3, "h": 4, "z": 5}, "w1"],
    [{"type": "text", "x": "5", "y": 1.9, "w": 0, "h": -2, "z": True}, "w1"],
    [{"type": "text", "x": "abc"}, "w1"],
    [{"type": "text", "w": None}, "w1"],
    [{"type": "text", "x": None}, "w1"],
    [{"type": "text", "x": []}, "w1"],
    [{"type": "text", "x": float("nan")}, "w1"],
    [{"type": "text", "x": float("inf")}, "w1"],
    [{"type": "text", "x": 5, "w": 100, "h": 20, "props": {"text": "Hi"}}, "w1"],
    [{"type": "text", "props": {"unknown_prop": 1, "size": 99}}, "w1"],
    [{"type": "text", "props": []}, "w1"],
    [{"type": "text", "props": "x"}, "w1"],
    [{"type": "text", "props": None}, "w1"],
    [{"type": "text", "props": {"color": "prism", "prism": True, "glow": 2.5}}, "w1"],
    [{"type": "value", "w": 50, "h": 60, "props": {"source": "gpu_temp"}}, "w1"],
    [{"type": "gauge", "x": -10, "y": -20}, "w1"],
    [{"type": "bar", "z": -1, "props": {"style": "segments"}}, "w1"],
    [{"type": "graph", "props": {"seconds": 120}}, "w1"],
    [{"type": "clock", "props": {"format": "%H:%M"}}, "w1"],
    [{"type": "image", "props": {"path": "fake.png"}}, "w1"],
    [{"type": "rect", "props": {"fill": "#00e5ff", "pattern": "stripes"}}, "w1"],
    [{"type": "text", "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0, "z": 5.0}, "w1"],
]


def gen_widget_args(rng):
    r = rng.random()
    if r < 0.1:
        return [rand_json(rng, 1), rng.choice(["w1", "fb", 5, "x"])]
    w = {"type": rng.choice(WIDGET_TYPES_POOL)}
    if rng.random() < 0.9:
        w["id"] = rng.choice(["t1", "", 0, None, ["a"], 5, True, "đ"])
    for k in ("x", "y", "w", "h", "z"):
        if rng.random() < 0.75:
            w[k] = rng.choice([0, 1, 2, 5, 10, 100, -1, -10, 1.9, 2.5, "5", " 5 ", "5.0",
                               "abc", None, True, False, []])
    if rng.random() < 0.6:
        w["props"] = rng.choice([
            {}, {"text": "Hi"}, {"size": 99, "unknown": 1}, {"color": "prism"},
            {"prism": True}, {"glow": 2.5}, {"source": "gpu_temp", "decimals": 2},
            [], "x", None, {"unit": ""},
        ])
    return [w, rng.choice(["w1", "fb", "w10", 5, True])]


NORM_LAYOUT_FIXED = [
    [None, None],
    ["lay", None],
    ["lay", []],
    ["lay", 5],
    ["lay", "x"],
    ["lay", True],
    ["lay", {}],
    ["lay", {"name": "Fake"}],
    ["lay", {"name": ""}],
    ["lay", {"name": 0}],
    ["lay", {"name": None}],
    ["lay", {"name": 5}],
    ["lay", {"name": True}],
    ["lay", {"name": ["a"]}],
    ["lay", {"orient": "portrait"}],
    ["lay", {"orient": " PORTRAIT "}],
    ["lay", {"orient": "square"}],
    ["lay", {"orient": None}],
    ["lay", {"orient": 5}],
    ["lay", {"orient": True}],
    ["lay", {"orient": ""}],
    ["lay", {"widgets": []}],
    ["lay", {"widgets": None}],
    ["lay", {"widgets": {}}],
    ["lay", {"widgets": {"a": 1}}],
    ["lay", {"widgets": "ab"}],
    ["lay", {"widgets": 5}],
    ["lay", {"widgets": True}],
    ["lay", {"widgets": [None, 5, "x"]}],
    ["lay", {"widgets": [{"type": "text"}, {"type": "bogus", "x": 1}]}],
    ["lay", {"widgets": [{"type": "text", "x": "5", "y": 1.9, "w": 0, "h": -2, "z": True,
                          "props": {"text": "Hi"}, "id": "t1"}, {"type": "text", "id": 0}]}],
    ["lay", {"widgets": [{"type": "text", "x": "abc"}]}],
    ["lay", {"widgets": [{"type": "text", "x": float("nan")}]}],
    ["lay", {"widgets": [{"type": "text", "x": float("inf")}]}],
    ["lay", {"template": "toigian"}],
    ["lay", {"template": ""}],
    ["lay", {"template": None}],
    ["lay", {"template": 5}],
    ["lay", {"template": 0}],
    ["lay", {"rev": 1}],
    ["lay", {"rev": "2"}],
    ["lay", {"rev": 1.5}],
    ["lay", {"rev": None}],
    ["lay", {"rev": True}],
    ["lay", {"rev": "x"}],
    ["lay", {"rev": [1]}],
    ["lay", {"rev": float("inf")}],
    ["lay", {"rev": float("nan")}],
    ["lay", {"edited": True}],
    ["lay", {"edited": False}],
    ["lay", {"edited": 0}],
    ["lay", {"edited": 1}],
    ["lay", {"edited": ""}],
    ["lay", {"edited": "yes"}],
    ["lay", {"edited": None}],
    ["lay", {"edited": []}],
    ["lay", {"template": "toigian", "rev": 3, "edited": True}],
    [5, {"name": 5, "orient": "portrait", "background": {"type": "video"}, "widgets": []}],
    [None, {"name": "Fake", "orient": "landscape", "background": None, "widgets": []}],
    [True, {"name": "Fake"}],
    [["x"], {"name": "Fake"}],
]


def gen_layout_args(rng):
    r = rng.random()
    if r < 0.1:
        return [rng.choice(["lay", "lay_1", "", None, 5, True]), rand_json(rng, 1)]
    lay = {}
    if rng.random() < 0.8:
        lay["name"] = rng.choice(["Fake", "Bố cục", "", None, 0, 5, True, ["x"]])
    if rng.random() < 0.7:
        lay["orient"] = rng.choice(["landscape", "portrait", " PORTRAIT ", "square", "", None, 5, True])
    if rng.random() < 0.6:
        lay["background"] = rng.choice([
            {"type": "color", "value": "#05070c"}, {"type": "video"}, {"type": "image"},
            {"type": "gif", "value": ""}, {}, None, "x", 5,
        ])
    if rng.random() < 0.85:
        widgets = []
        for _ in range(rng.randrange(0, 4)):
            if rng.random() < 0.2:
                widgets.append(rand_json(rng, 1))
            else:
                w = {"type": rng.choice(WIDGET_TYPES_POOL)}
                for k in ("x", "y", "w", "h", "z"):
                    if rng.random() < 0.6:
                        w[k] = rng.choice([0, 1, 2, 5, 100, -1, 1.9, "5", " 5 ", "abc",
                                           None, True, False])
                if rng.random() < 0.5:
                    w["props"] = rng.choice([{}, {"text": "Fake", "size": 12},
                                             {"source": "cpu_temp"}, {"prism": True}, [], None])
                if rng.random() < 0.4:
                    w["id"] = rng.choice(["t1", "", 0, None, ["a"], 5, True])
                widgets.append(w)
        lay["widgets"] = widgets
    if rng.random() < 0.4:
        lay["template"] = rng.choice(["toigian", "", None, 0, 5, True])
    if rng.random() < 0.4:
        lay["rev"] = rng.choice([1, 2, 3, "3", 1.5, None, True, "x", [1]])
    if rng.random() < 0.3:
        lay["edited"] = rng.choice([True, False, 0, 1, "", "yes", None, []])
    return [rng.choice(["lay", "lay_1", "", None, 5, True]), lay]


BLANK_FIXED = [
    [],
    ["Fake"],
    ["Fake", "portrait"],
    [None, "portrait"],
    [0, "landscape"],
    [5, 5],
    [True, None],
    [["x"], {"a": 1}],
    ["", ""],
    ["Bố cục mới"],
    [None, None],
    ["Fake", ""],
    ["Fake", " PORTRAIT "],
    ["điện", "dọc"],
    [False, False],
    [1.5, 2.5],
    ["", None],
]


def gen_blank(rng):
    n = rng.randrange(0, 3)
    args = []
    if n >= 1:
        args.append(rng.choice(["Fake", "Bố cục mới", "", None, 0, 5, True, False, ["x"],
                                {"a": 1}, "điện"]))
    if n >= 2:
        args.append(rng.choice(["landscape", "portrait", "", None, 5, True, False,
                                " PORTRAIT ", "square"]))
    return args


# ============================================== turzx: fill_cfg =============


def _layout_small(rng, name=None, widgets=True):
    lay = {
        "name": rng.choice(["Fake layout", "", "Bố cục", None, 5]) if name is None else name,
        "orient": rng.choice(["landscape", "portrait", "bad", None]),
        "background": rng.choice(
            [{"type": "color", "value": "#05070c"}, {"type": "video"},
             {"type": "image", "value": "x.png", "fit": "contain"}, {}]
        ),
        "widgets": [],
    }
    if widgets and rng.random() < 0.6:
        lay["widgets"].append(
            {"type": "text", "x": rng.choice([0, 1, 10]), "y": 2, "w": 100, "h": 20,
             "props": {"text": "Fake", "size": 12}}
        )
    if rng.random() < 0.3:
        lay["edited"] = True
    if rng.random() < 0.25:
        lay["template"] = rng.choice(["toigian", "missing", ""])
    if rng.random() < 0.25:
        lay["rev"] = rng.choice([1, 2, 3, "3", "x", 1.5, None])
    return lay


def gen_turzx_cfg(rng, with_default=False):
    layouts = {}
    names = ["a", "b", "main", "only", "lay1", "x"]
    rng.shuffle(names)
    for nm in names[: rng.randrange(1, 4)]:
        layouts[nm] = _layout_small(rng)
    t = {"layouts": layouts}
    if rng.random() < 0.85:
        t["active"] = rng.choice(list(layouts) + ["missing", "", 5, None])
    if rng.random() < 0.5:
        t["enabled"] = rng.choice([True, False, 0, 1, "x", None, []])
    if rng.random() < 0.65:
        t["brightness"] = rng.choice([80, 0, 100, 120, -5, "50", " 60 ", 55.9, True, False,
                                      None, "abc", 39.5, 100.9])
    if rng.random() < 0.55:
        t["rotate"] = rng.choice([0, 90, 180, 270, 360, 450, -90, -270, "90", "abc", 45, True,
                                  False, 89.9, 90.9])
    if rng.random() < 0.55:
        t["fps"] = rng.choice([1, 2, 5, 10, 11, 0, -1, 2.5, 3.5, "4", " 6 ", "abc", None, True,
                               False, 1.4, 9.6])
    if rng.random() < 0.45:
        t["quota_state"] = rng.choice(["", "ok", None, 0, 5, True, False, 1.5, ["x"], {"a": 1}])
    if rng.random() < 0.25:
        t["extra"] = rand_json(rng, 1)
    cfg = {"turzx": t}
    if rng.random() < 0.3:
        cfg["other"] = rand_json(rng, 1)
    return cfg


FILL_CFG_FIXED = [
    [{}],
    [{"turzx": {"layouts": "x"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "missing"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": ""}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": 5}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": ["a"]}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "enabled": False}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "enabled": 0}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "enabled": "x"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": 120}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": -5}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": 55.9}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": True}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": None}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": " 60 "}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": "abc"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": float("nan")}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": float("inf")}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": 90}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": 360}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": 450}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": -90}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": 45}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": 90.9}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": "90"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": True}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "rotate": float("inf")}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": 0}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": 11}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": 2.5}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": 3.5}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": " 6 "}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": "abc"}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "fps": float("inf")}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "quota_state": None}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "quota_state": 0}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "quota_state": ["x"]}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "quota_state": {"a": 1}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=1)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=3)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev="3")}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian")}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="missing", rev=1)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=1, edited=True)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, rev=3)}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, rev=1, template="toigian",
                                     edited=False)}}}],
    [{"turzx": {"layouts": {"goc": dict(TINY_LAYOUT)}}}],
    [{"turzx": {"layouts": {"goc": dict(TINY_LAYOUT, edited=True)}}}],
    [{"turzx": {"layouts": {"goc": dict(TINY_LAYOUT, rev=3)}}}],
    [{"turzx": {"layouts": {"goc": dict(TINY_LAYOUT, template="toigian", rev=1)}}}],
    [{"turzx": {"layouts": {"doc": dict(TINY_LAYOUT)}}}],
    [{"turzx": {"layouts": {"b": dict(TINY_LAYOUT), "a": dict(TINY_LAYOUT)}, "active": "b"}}],
    [{"turzx": {"layouts": {"a": "not layout"}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "brightness": True, "rotate": -90,
                "fps": 99, "enabled": 0, "quota_state": 0}}],
    [[]],
    [None],
]
# giu file mau gon: bo bot vai ca trung lap (van co >= 40 ca)
FILL_CFG_FIXED = FILL_CFG_FIXED[:62]


def gen_fill_cfg(rng):
    cfg = gen_turzx_cfg(rng)
    return [cfg]


# ============================================== turzx: layout mgmt ========


def _uuid_hex(rng):
    h = uuid.UUID(int=rng.getrandbits(128)).hex
    style = rng.randrange(5)
    if style == 0:
        return h
    if style == 1:
        return h.upper()
    if style == 2:
        return str(uuid.UUID(hex=h))
    if style == 3:
        return "{" + str(uuid.UUID(hex=h)) + "}"
    return "urn:uuid:" + str(uuid.UUID(hex=h))


NEW_ID_FIXED = [
    [{}, ["a" * 32]],
    [{"layout_aaaaaaaa": 1}, ["a" * 32, "b" * 32]],
    [{"layout_aaaaaaaa": 1, "layout_bbbbbbbb": 2}, ["a" * 32, "b" * 32, "c" * 32]],
    [{"x": 1}, ["AB" * 16]],
    [{"x": 1}, [str(uuid.UUID(hex="d" * 32))]],
    [{"x": 1}, ["urn:uuid:" + str(uuid.UUID(int=1))]],
    [{"x": 1}, ["{" + str(uuid.UUID(int=2)) + "}"]],
    [{"x": 1}, ["zz" * 16]],
    [{"x": 1}, ["abc"]],
    [{"x": 1}, []],
    [{"layout_aaaaaaaa": 1}, ["a" * 32]],
    [["layout_aaaaaaaa"], ["a" * 32, "b" * 32]],
    ["xx layout_aaaaaaaa yy", ["a" * 32]],
    [5, ["a" * 32]],
    [None, ["a" * 32]],
    [[], ["a" * 32]],
    [{}, [str(uuid.UUID(int=0))]],
    [{}, ["0" * 31 + "1"]],
    [{"layout_00000001": 1}, ["0" * 31 + "1", "0" * 31 + "2"]],
    [{"layout_00000001": 1, "layout_00000002": 2}, ["0" * 31 + "1", "0" * 31 + "2",
                                                     "0" * 31 + "3"]],
    [{"x": 1}, ["GG" * 16]],
    [{"x": 1}, [" " * 32]],
    [{"x": 1}, ["-" * 32]],
    [{"x": 1}, ["a" * 33]],
    [{"x": 1}, ["a" * 64]],
]


def gen_new_id(rng):
    r = rng.random()
    if r < 0.12:
        return [rng.choice([[], 5, None, "x", True]), [_uuid_hex(rng)]]
    uuids = [_uuid_hex(rng) for _ in range(rng.randrange(1, 4))]
    layouts = {}
    for _ in range(rng.randrange(0, 3)):
        layouts[rng.choice(["a", "b", "main", "layout_aaaaaaaa", "x"])] = rng.choice([1, "x"])
    if uuids and rng.random() < 0.5:
        layouts["layout_" + uuid.UUID(hex=uuids[0].replace("urn:uuid:", "").replace(
            "uuid:", "").strip("{}").replace("-", "")).hex[:8]] = 1
    if rng.random() < 0.15:
        uuids = uuids[:1]
    return [layouts, uuids]


def _method_cfg(rng):
    return gen_turzx_cfg(rng)


ADD_FIXED = [
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, None, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, "Fake name",
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, "Fake name",
     ["a" * 32, "b" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "", "", ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, 0, 0, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, False, False, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "missing", None,
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "missing", "X",
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, 5, None, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, True, None, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "toigian", None,
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "toigian", "Fake tpl",
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "goc", None,
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, 5, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, True,
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, ["x"],
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, {"a": 1},
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=1)},
                "active": "a"}}, None, None, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "b"}},
     None, None, ["a" * 32, "b" * 32]],
    [{"turzx": {"layouts": {"layout_aaaaaaaa": dict(TINY_LAYOUT)}, "active": "a"}}, None,
     None, ["a" * 32, "b" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}}, "active": "a"}, ["toigian"], None,
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, "Điện 😀",
     ["a" * 32]],
]

DELETE_FIXED = [
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}}, "a"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "b"}}, "a"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}}, "b"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}}, "active": "a"}, "a"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}}, "z"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     "missing"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}}, 5],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     None],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     True],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     ["a"]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     ""],
    [{"turzx": {"layouts": {"b": dict(TINY_LAYOUT), "a": dict(TINY_LAYOUT)}, "active": "b"}},
     "b"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT),
                            "c": dict(TINY_LAYOUT)}, "active": "b"}}, "b"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT),
                            "c": dict(TINY_LAYOUT)}, "active": "zzz"}}, "a"],
]

DUP_FIXED = [
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, name="Fake A")}, "active": "a"}}, "a",
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "a", ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, name="")}, "active": "a"}}, "a", ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, name=None)}, "active": "a"}}, "a",
     ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=3, edited=True)},
                "active": "a"}}, "a", ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "z", ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, 5, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, True, ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, ["a"], ["a" * 32]],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, name="Fake A"),
                            "b": dict(TINY_LAYOUT)}, "active": "b"}}, "a",
     ["a" * 32, "b" * 32]],
    [{"turzx": {"layouts": {"layout_aaaaaaaa": dict(TINY_LAYOUT)}, "active": "a"}}, "a",
     ["a" * 32, "b" * 32]],
]

SAVE_PATCH_FIXED = [
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, None],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, []],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, "x"],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, 5],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, name="Old")}, "active": "a"}},
     {"layouts": {"a": {"name": "Renamed", "orient": "landscape",
                        "background": {"type": "color", "value": "#000000"},
                        "widgets": []}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "Renamed"}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT, template="toigian", rev=3, edited=True)},
                "active": "a"}},
     {"layouts": {"a": {"name": "Renamed", "widgets": []}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R", "template": "toigian", "rev": 1, "edited": False}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"b": {"name": "New B", "widgets": []}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": 5, "b": "x", "c": None, "d": []}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"layouts": []}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"layouts": "x"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"enabled": False}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"enabled": 0}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"enabled": "x"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"brightness": 120}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"brightness": -5}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"brightness": " 60 "}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"brightness": "abc"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"brightness": None}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"rotate": 90}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"rotate": 45}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"rotate": -90}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"rotate": "abc"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"fps": 0}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"fps": 99}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"fps": 2.5}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"fps": "abc"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}}, {"active": "zzz"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"active": "b"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"active": 5}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"active": None}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"active": "a", "quota_state": "ok"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"quota_state": None}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"quota_state": ["x"]}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT), "b": dict(TINY_LAYOUT)}, "active": "a"}},
     {"quota_state": {"a": 1}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"brightness": 50, "rotate": 270, "fps": 7, "enabled": True, "active": "a",
      "quota_state": "x"}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R", "widgets": [
         {"type": "text", "x": 1, "y": 2, "w": 100, "h": 20, "props": {"text": "Fake"}}]}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R", "widgets": [
         {"type": "bogus"}, {"type": "text", "x": "bad"}]}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R", "template": "toigian", "rev": "3"}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R", "edited": True}, "b": {"name": "B"}}}],
    [{"turzx": {"layouts": {"a": dict(TINY_LAYOUT)}, "active": "a"}},
     {"layouts": {"a": {"name": "R"}}, "unknown_patch_key": 1}],
]


def gen_add(rng):
    cfg = _method_cfg(rng)
    template_id = rng.choice([None, "", "missing", "toigian", 5, True, 0, "goc"])
    name = rng.choice([None, "", "Fake name", 0, 5, True, "Điện 😀"])
    uuids = [_uuid_hex(rng) for _ in range(rng.randrange(1, 3))]
    return [cfg, template_id, name, uuids]


def gen_delete(rng):
    cfg = _method_cfg(rng)
    keys = list(cfg["turzx"]["layouts"].keys())
    idv = rng.choice(keys + ["missing", "z", 5, None, True, "", ["a"]])
    return [cfg, idv]


def gen_dup(rng):
    cfg = _method_cfg(rng)
    keys = list(cfg["turzx"]["layouts"].keys())
    idv = rng.choice(keys + ["missing", "z", 5, None, True, "", ["a"]])
    uuids = [_uuid_hex(rng) for _ in range(rng.randrange(1, 3))]
    return [cfg, idv, uuids]


def gen_save_patch(rng):
    cfg = _method_cfg(rng)
    keys = list(cfg["turzx"]["layouts"].keys())
    patch = {}
    if rng.random() < 0.7:
        layouts = {}
        for _ in range(rng.randrange(0, 3)):
            if rng.random() < 0.25:
                layouts[rng.choice(keys + ["new1", "new2"])] = rng.choice([5, "x", None, []])
            else:
                lay = {
                    "name": rng.choice(["Renamed", "", "Bố cục", None, 5]),
                    "orient": rng.choice(["landscape", "portrait", "bad"]),
                    "widgets": [] if rng.random() < 0.6 else [
                        {"type": "text", "x": 1, "y": 2, "w": 100, "h": 20,
                         "props": {"text": "Fake"}}
                    ],
                }
                if rng.random() < 0.3:
                    lay["template"] = rng.choice(["toigian", "missing"])
                if rng.random() < 0.3:
                    lay["rev"] = rng.choice([1, 3, "3"])
                if rng.random() < 0.3:
                    lay["edited"] = rng.choice([True, False])
                layouts[rng.choice(keys + ["new1", "new2"])] = lay
        patch["layouts"] = layouts
    for k, vals in (
        ("enabled", [True, False, 0, 1, "x", None]),
        ("brightness", [80, 0, 100, 120, -5, " 60 ", "abc", None, False]),
        ("rotate", [0, 90, 180, 270, 360, 450, -90, 45, "90", "abc", True, None]),
        ("fps", [1, 2, 5, 10, 11, 0, 2.5, " 6 ", "abc", None, True]),
        ("active", keys + ["missing", "", 5, None]),
        ("quota_state", ["", "ok", None, 0, 5, True, ["x"], {"a": 1}]),
    ):
        if rng.random() < 0.45:
            patch[k] = rng.choice(vals)
    if rng.random() < 0.1:
        patch["unknown_patch_key"] = rand_json(rng, 1)
    return [cfg, patch]


# ============================================================ ghi mau ======


def build(seed):
    rec = Rec()
    try:
        # --- config ---
        rng = rng_for(seed, "config.config_path")
        cases = cases40(rng, ENV_FIXED, gen_env)
        run1(rec, "config.config_path", cases, cfg_config_path)

        rng = rng_for(seed, "config.migrate")
        cases = cases40(rng, MIGRATE_FIXED, gen_migrate_cfg)
        run1(rec, "config.migrate", cases, lambda c: RL._migrate(c))

        rng = rng_for(seed, "config.load_config_text")
        cases = cases40(rng, LOAD_TEXT_FIXED, gen_load_text)
        run1(rec, "config.load_config_text", cases, lambda t: cfg_load_text(t))

        rng = rng_for(seed, "config.save_config_text")
        cases = cases40(rng, SAVE_FIXED, gen_save_cfg)
        run1(rec, "config.save_config_text", cases, lambda c: cfg_save_text(c))

        rng = rng_for(seed, "config.load_save_text")
        cases = cases40(rng, LOAD_TEXT_FIXED, gen_load_text)
        run1(rec, "config.load_save_text", cases, lambda t: cfg_load_save_text(t))

        rng = rng_for(seed, "config.ensure_gpu_cfg")
        cases = cases40(rng, GPU_FIXED, gen_gpu_cfg)
        run1(rec, "config.ensure_gpu_cfg", cases,
             lambda c: astryx_api._ensure_gpu_cfg(c), mutating=True)

        rng = rng_for(seed, "config.ensure_ssd_cfg")
        cases = cases40(rng, SSD_FIXED, gen_ssd_cfg)
        run1(rec, "config.ensure_ssd_cfg", cases,
             lambda c: astryx_api._ensure_ssd_cfg(c), mutating=True)

        rng = rng_for(seed, "config.load_rig_text")
        cases = cases40(rng, RIG_TEXTS, gen_rig_text)
        run1(rec, "config.load_rig_text", cases, lambda t: cfg_load_rig_text(t))

        rng = rng_for(seed, "config.load_board_meta_text")
        cases = cases40(rng, BOARD_TEXTS, gen_board_text)
        run1(rec, "config.load_board_meta_text", cases, lambda t: cfg_load_board_text(t))

        rng = rng_for(seed, "config.fill_rig_cfg")
        cases = cases40(rng, FILL_RIG_FIXED, gen_fill_rig_cfg)
        run1(rec, "config.fill_rig_cfg", cases, lambda c: astryx_api._fill_rig_cfg(c))

        rng = rng_for(seed, "config.ota_fill_cfg")
        cases = cases40(rng, OTA_FIXED, gen_ota_cfg)
        run1(rec, "config.ota_fill_cfg", cases, lambda c: ota.fill_cfg(c), mutating=True)

        def init_cfg(c):
            c.setdefault("ui_theme", "system")
            if c.get("ui_skin") not in astryx_api.UI_SKINS:
                c["ui_skin"] = "rog"
            astryx_api._fill_rig_cfg(c)
            aura_mb.fill_cfg(c)
            fan_mb.fill_cfg(c)
            ene_dram.fill_cfg(c)
            astryx_api._ensure_gpu_cfg(c)
            astryx_api._ensure_ssd_cfg(c)
            water_cfg.fill_cfg(c)
            TS.fill_cfg(c)
            ota.fill_cfg(c)
            return c

        rng = rng_for(seed, "config.init_cfg")
        cases = cases40(rng, INIT_FIXED, gen_init_cfg)
        run1(rec, "config.init_cfg", cases, init_cfg)

        rng = rng_for(seed, "config.store_commit")
        cases = cases40(rng, COMMIT_FIXED, gen_store_commit)
        run(rec, "config.store_commit", cases,
            lambda cfg, applied, what: cfg_store_commit(cfg, applied, what))

        rng = rng_for(seed, "config.store_persisted")
        cases = cases40(rng, PERSIST_FIXED, gen_store_persisted)
        run(rec, "config.store_persisted", cases,
            lambda cfg, applied: cfg_store_persisted(cfg, applied))

        rng = rng_for(seed, "config.store_flow")
        cases = cases40(rng, STORE_FLOW_FIXED, gen_store_flow)
        run(rec, "config.store_flow", cases,
            lambda cfg, applied, whats: cfg_store_flow(cfg, applied, whats))

        # --- turzx_cfg ---
        rng = rng_for(seed, "turzx_cfg.parse_color")
        cases = cases40(rng, PARSE_FIXED, gen_parse_color)
        run(rec, "turzx_cfg.parse_color", cases, ts_parse_color)

        rng = rng_for(seed, "turzx_cfg.color_rgba")
        cases = cases40(rng, COLOR_RGBA_FIXED, gen_color_rgba)
        run(rec, "turzx_cfg.color_rgba", cases, ts_color_rgba)

        rng = rng_for(seed, "turzx_cfg.is_prism_str")
        cases = cases40(rng, PRISM_STR_FIXED, gen_prism_str)
        run(rec, "turzx_cfg.is_prism_str", cases, ts_is_prism_str)

        rng = rng_for(seed, "turzx_cfg.is_prism")
        cases = cases40(rng, IS_PRISM_FIXED, gen_is_prism)
        run(rec, "turzx_cfg.is_prism", cases, ts_is_prism)

        rng = rng_for(seed, "turzx_cfg.prism_color_at")
        cases = cases40(rng, PRISM_COLOR_FIXED, gen_prism_color)
        run(rec, "turzx_cfg.prism_color_at", cases, ts_prism_color_at)

        rng = rng_for(seed, "turzx_cfg.to_float")
        cases = cases40(rng, TO_FLOAT_FIXED, gen_to_float)
        run(rec, "turzx_cfg.to_float", cases, ts_to_float)

        rng = rng_for(seed, "turzx_cfg.unit_from")
        cases = cases40(rng, UNIT_FIXED, gen_unit_from)
        run(rec, "turzx_cfg.unit_from", cases, ts_unit_from)

        rng = rng_for(seed, "turzx_cfg.source_meta")
        cases = cases40(rng, SOURCE_KEYS, gen_source_key)
        run1(rec, "turzx_cfg.source_meta", cases, ts_source_meta)

        rng = rng_for(seed, "turzx_cfg.normalize_background")
        cases = cases40(rng, BG_FIXED, gen_bg)
        run(rec, "turzx_cfg.normalize_background", cases, ts_normalize_background)

        rng = rng_for(seed, "turzx_cfg.normalize_widget")
        cases = cases40(rng, NORM_WIDGET_FIXED, gen_widget_args)
        run(rec, "turzx_cfg.normalize_widget", cases, ts_normalize_widget)

        rng = rng_for(seed, "turzx_cfg.normalize_layout")
        cases = cases40(rng, NORM_LAYOUT_FIXED, gen_layout_args)
        run(rec, "turzx_cfg.normalize_layout", cases, ts_normalize_layout)

        rng = rng_for(seed, "turzx_cfg.blank_layout")
        cases = cases40(rng, BLANK_FIXED, gen_blank)
        run(rec, "turzx_cfg.blank_layout", cases, ts_blank_layout)

        rng = rng_for(seed, "turzx_cfg.fill_cfg")
        cases = cases40(rng, FILL_CFG_FIXED, gen_fill_cfg)
        run(rec, "turzx_cfg.fill_cfg", cases, ts_fill_cfg)

        rng = rng_for(seed, "turzx_cfg.new_layout_id")
        cases = cases40(rng, NEW_ID_FIXED, gen_new_id)
        run(rec, "turzx_cfg.new_layout_id", cases, ts_new_layout_id)

        rng = rng_for(seed, "turzx_cfg.add_layout")
        cases = cases40(rng, ADD_FIXED, gen_add)
        run(rec, "turzx_cfg.add_layout", cases,
            lambda cfg, tid, name, uuids: _ts_method(cfg, "turzx_add_layout", tid, name,
                                                     uuids=uuids))

        rng = rng_for(seed, "turzx_cfg.delete_layout")
        cases = cases40(rng, DELETE_FIXED, gen_delete)
        run(rec, "turzx_cfg.delete_layout", cases,
            lambda cfg, idv: _ts_method(cfg, "turzx_delete_layout", idv))

        rng = rng_for(seed, "turzx_cfg.duplicate_layout")
        cases = cases40(rng, DUP_FIXED, gen_dup)
        run(rec, "turzx_cfg.duplicate_layout", cases,
            lambda cfg, idv, uuids: _ts_method(cfg, "turzx_duplicate_layout", idv,
                                               uuids=uuids))

        rng = rng_for(seed, "turzx_cfg.save_patch")
        cases = cases40(rng, SAVE_PATCH_FIXED, gen_save_patch)
        run(rec, "turzx_cfg.save_patch", cases,
            lambda cfg, patch: _ts_method(cfg, "turzx_save", patch))

        run(rec, "turzx_cfg.default_layouts", [[]], lambda: TS.default_layouts())
        run(rec, "turzx_cfg.templates", [[]], lambda: TS.templates())
        run(rec, "turzx_cfg.widget_types", [[]], lambda: TS.widget_types())
    finally:
        cleanup_tmp()
    return rec


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()
    cleanup_tmp()
    try:
        rec = build(ns.seed)
    finally:
        cleanup_tmp()
    with open(ns.out, "w", encoding="utf-8", newline="") as f:
        for obj in rec.lines:
            f.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n")
    print("ghi %d dong -> %s" % (len(rec.lines), ns.out))


if __name__ == "__main__":
    main()
