#!/usr/bin/env python3
"""Ghi hanh vi LED RAM ENE (ene_dram.py) cho parity Rust.

Moi dong JSONL co dang:

    {"fn": "<ten>", "args": [scenario], "out": {...}}

`fn` la mot trong:
    ene.detect      - EneDram.detect()
    ene.apply       - EneDram.apply(effect, colors, speed=..., brightness=...)
    ene.off         - EneDram.off()
    ene.read_state  - EneDram.read_state()
    ene.restore     - EneDram.restore(states)
    ene.test_pattern- EneDram.test_pattern(seconds=..., sleep=fake)
    ene.forbidden_aa- detect() roi goi thang _write_reg(dev, 0x80A0, 0xAA)
                      de kiem tra chan ghi flash (khong bao gio gui ra bus).

`scenario` (args[0]):
    name                ten ca (chi de doc)
    devices             [{bus_port, addr, name, leds, mode, speed, direct,
                          direction, colors, direct_colors}]
                          colors/direct_colors la byte tho trong thanh ghi
                          (thu tu R,B,G cho tung LED) nhu FakeEne trong
                          tests/test_ene_dram.py.
    faults              [{op:"read"|"write", bus_port, addr, reg, skip, rc}]
                          loi khi thao tac logic thu (skip+1) tren cap
                          (op, bus_port, addr, reg); chi loi mot lan.
    rust_expect_reject  true: Python (0x70..0x77) ghi duoc nhung Rust/core
                          chi cho 0x71/0x73 -> Rust phai tra loi va khong ghi.
    effect/colors/speed/brightness   tham so ene.apply
    states                           tham so ene.restore
    seconds                          tham so ene.test_pattern

`out`:
    result              {"ok":true, ...} hoac
                          {"ok":false, "kind": "<ten lop Python>", "msg": "..."}
                          detect -> ok + devices; read_state -> ok + state;
                          test_pattern -> ok + state (trang thai cu).
    reads               [{order, bus_port, addr, reg, ok}]
                          tung lan doc thanh ghi logic (ke ca doc ten/so LED
                          khi detect; khong gom read_byte kiem tra hien dien).
    writes              [{order, bus_port, addr, reg, val, ok}]
                          tung lan ghi thanh ghi logic (ke ca lan bi loi).
                          Ghi con tro/index SMBus khong nam trong log nay.
    sleeps              [giay] cac lan test_pattern goi sleep gia.

Tat ca cac ca chay tren EneDram THAT voi FakeBus SMBus va sleep gia.
Cung seed -> file giong tung byte (TZ=UTC0, khong dung set/dict khong xac
dinh). Ca co dinh chay truoc, sau do la cac ca sinh tu random.Random(seed).
"""
from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import ene_dram  # noqa: E402
from ene_dram import EneDram  # noqa: E402

REG_INDEX = 0x00
REG_DATA_RW = 0x01
REG_DATA_RD = 0x81
FUNCS = [
    "ene.detect",
    "ene.apply",
    "ene.off",
    "ene.read_state",
    "ene.restore",
    "ene.test_pattern",
]
EFFECTS = ["static", "breathing", "flash", "spectrum", "rainbow", "off"]
NAME_71 = "AUDA0-E6K5-0101"
NAME_73 = "AUMA0-E6K5-0101"
INVALID_NAMES = [
    "SPD-HUB-DDR5", "AUDB0-OTHER-0000", "auda0-lower-000",
    "XXXX-UNKNOWN-00", "AUD", "UDA0-NOPE-0000", "",
]


# ===========================================================================
# enc: JSON an toan, giu bytes / float dac biet (giong record_dev_aura.py)
# ===========================================================================
def enc(v):
    if isinstance(v, bool):
        return v
    if isinstance(v, (bytes, bytearray, memoryview)):
        return {"$b": bytes(v).hex()}
    if isinstance(v, float):
        if math.isnan(v) or math.isinf(v) or (v == 0.0 and math.copysign(1.0, v) < 0):
            return {"$f": repr(v)}
        return v
    if isinstance(v, (list, tuple)):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        return {str(k): enc(x) for k, x in v.items()}
    if v is None or isinstance(v, (int, str)):
        return v
    raise TypeError(f"enc: {type(v)!r}")


# ===========================================================================
# Thiet bi gia + bus ghi lai thao tac logic
# ===========================================================================
class Dev:
    def __init__(self, spec):
        self.spec = spec
        self.regs = {}
        raw = str(spec["name"]).encode("ascii", "replace")[:16]
        for i in range(16):
            self.regs[0x1000 + i] = raw[i] if i < len(raw) else 0
        self.regs[0x1C02] = int(spec.get("leds", 8)) & 0xFF
        self.regs[0x8021] = int(spec.get("mode", 5)) & 0xFF
        self.regs[0x8022] = int(spec.get("speed", 2)) & 0xFF
        self.regs[0x8020] = int(spec.get("direct", 0)) & 0xFF
        self.regs[0x8023] = int(spec.get("direction", 0)) & 0xFF
        self.regs[0x80A0] = 1
        for i, v in enumerate(spec.get("colors", [])):
            self.regs[0x8160 + i] = int(v) & 0xFF
        for i, v in enumerate(spec.get("direct_colors", [])):
            self.regs[0x8100 + i] = int(v) & 0xFF
        self.pointer = 0


class Recorder:
    def __init__(self, faults):
        self.reads = []
        self.writes = []
        self.faults = copy.deepcopy(faults or [])
        for f in self.faults:
            f["_seen"] = 0
            f["_done"] = False

    @staticmethod
    def _reg(pointer):
        return ((pointer & 0xFF) << 8) | ((pointer >> 8) & 0xFF)

    def fault(self, op, port, addr, reg):
        for f in self.faults:
            if (f.get("op") == op and int(f.get("bus_port", 0)) == port
                    and int(f.get("addr", -1)) == addr
                    and int(f.get("reg", -1)) == reg):
                skip = int(f.get("skip", 0))
                if f["_seen"] < skip:
                    f["_seen"] += 1
                    continue
                if not f["_done"]:
                    f["_done"] = True
                    return int(f.get("rc", -5))
        return None

    def log_read(self, port, addr, reg, ok):
        self.reads.append({
            "order": len(self.reads),
            "bus_port": port,
            "addr": addr,
            "reg": reg,
            "ok": ok,
        })

    def log_write(self, port, addr, reg, val, ok):
        self.writes.append({
            "order": len(self.writes),
            "bus_port": port,
            "addr": addr,
            "reg": reg,
            "val": val,
            "ok": ok,
        })


class ParityBus:
    """SMBusInterface gia: tai hien FakeBus cua tests/test_ene_dram.py."""

    def __init__(self, port, devices, rec):
        self.PortID = port
        self.devices = devices
        self.rec = rec

    def i2c_smbus_read_byte(self, addr):
        return 0 if addr in self.devices else -19

    def i2c_smbus_write_word_data(self, addr, cmd, word):
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != REG_INDEX:
            return -22
        d.pointer = word
        return 0

    def i2c_smbus_read_byte_data(self, addr, cmd):
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != REG_DATA_RD:
            return -22
        reg = self.rec._reg(d.pointer)
        rc = self.rec.fault("read", self.PortID, addr, reg)
        if rc is not None:
            self.rec.log_read(self.PortID, addr, reg, False)
            return rc
        self.rec.log_read(self.PortID, addr, reg, True)
        return d.regs.get(reg, 0)

    def i2c_smbus_write_byte_data(self, addr, cmd, val):
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != REG_DATA_RW:
            return -22
        reg = self.rec._reg(d.pointer)
        rc = self.rec.fault("write", self.PortID, addr, reg)
        if rc is not None:
            self.rec.log_write(self.PortID, addr, reg, val, False)
            return rc
        self.rec.log_write(self.PortID, addr, reg, val, True)
        d.regs[reg] = val & 0xFF
        return 0

    def i2c_smbus_write_block_data(self, addr, cmd, length, data):
        return 0 if addr in self.devices else -19


def make_buses(devices, rec):
    by_port = {}
    for spec in devices:
        by_port.setdefault(int(spec["bus_port"]), []).append(spec)
    buses = []
    for port in sorted(by_port):
        devs = {}
        for spec in by_port[port]:
            devs[int(spec["addr"])] = Dev(spec)
        buses.append(ParityBus(port, devs, rec))
    return buses


def make_driver(devices, faults):
    rec = Recorder(faults)
    buses = make_buses(devices, rec)
    driver = EneDram(log=lambda m: None, buses_getter=lambda: buses)
    return driver, rec


def capture_state(devices):
    driver, _ = make_driver(devices, [])
    return driver.read_state()


# ===========================================================================
# Chay mot ca va ghi lai
# ===========================================================================
def run_case(fn, name, devices, faults=None, rust_expect_reject=False, **params):
    scenario = {"name": name, "devices": copy.deepcopy(devices)}
    if faults:
        scenario["faults"] = copy.deepcopy(faults)
    if rust_expect_reject:
        scenario["rust_expect_reject"] = True
    for k in sorted(params):
        scenario[k] = copy.deepcopy(params[k])

    rec = Recorder(faults)
    buses = make_buses(devices, rec)
    driver = EneDram(log=lambda m: None, buses_getter=lambda: buses)
    sleeps = []

    def fake_sleep(sec):
        sleeps.append(float(sec))

    try:
        if fn == "ene.detect":
            res = driver.detect()
            result = {"ok": True, "devices": res}
        elif fn == "ene.apply":
            driver.apply(params["effect"], params["colors"],
                         speed=params["speed"], brightness=params["brightness"])
            result = {"ok": True}
        elif fn == "ene.off":
            driver.off()
            result = {"ok": True}
        elif fn == "ene.read_state":
            res = driver.read_state()
            result = {"ok": True, "state": res}
        elif fn == "ene.restore":
            driver.restore(params["states"])
            result = {"ok": True}
        elif fn == "ene.test_pattern":
            res = driver.test_pattern(seconds=params["seconds"], sleep=fake_sleep)
            result = {"ok": True, "state": res}
        elif fn == "ene.forbidden_aa":
            driver.detect()
            devs = getattr(driver, "_devices", [])
            if not devs:
                raise ene_dram.EneError(
                    "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.")
            driver._write_reg(devs[0], 0x80A0, 0xAA)
            result = {"ok": True}
        else:
            raise AssertionError(f"fn khong ho tro: {fn}")
    except Exception as e:  # noqa: BLE001 - ghi lai dung loai/loi Python
        result = {"ok": False, "kind": type(e).__name__, "msg": str(e)}

    out = {
        "result": result,
        "writes": rec.writes,
        "reads": rec.reads,
        "sleeps": sleeps,
    }
    return {
        "fn": fn,
        "args": [enc(scenario)],
        "out": enc(out),
    }


# ===========================================================================
# Sinh thiet bi / tham so
# ===========================================================================
def raw_colors(leds, start=10, step=10):
    n = 3 * min(16, max(0, int(leds)))
    return [(start + step * i) % 256 for i in range(n)]


def mk_dev(port, addr, name, leds=8, mode=5, speed=2, direct=0, direction=0,
           colors=None, direct_colors=None):
    if colors is None:
        colors = raw_colors(leds)
    if direct_colors is None:
        direct_colors = [((i * 7 + 100) % 256) for i in range(3 * min(16, max(0, leds)))] \
            if direct else []
    return {
        "bus_port": int(port),
        "addr": int(addr),
        "name": str(name),
        "leds": int(leds),
        "mode": int(mode),
        "speed": int(speed),
        "direct": int(direct),
        "direction": int(direction),
        "colors": [int(v) & 0xFF for v in colors],
        "direct_colors": [int(v) & 0xFF for v in direct_colors],
    }


def fixed_lines():
    lines = []

    def add(fn, name, devices, faults=None, **params):
        lines.append(run_case(fn, name, devices, faults, **params))

    def add_div(fn, name, devices, faults=None, **params):
        lines.append(run_case(fn, name, devices, faults,
                              rust_expect_reject=True, **params))

    # ------------------------------------------------------------ detect --
    add("ene.detect", "detect_two_sticks", [
        mk_dev(0, 0x71, NAME_71, leds=8, mode=5, speed=4,
               colors=[255, 0, 0] * 8),
        mk_dev(0, 0x73, NAME_73, leds=4, mode=2, speed=1,
               colors=[10, 20, 30] * 4),
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
        mk_dev(0, 0x51, "SPD-HUB-DDR5", leds=8),
    ])
    add("ene.detect", "detect_unknown_only", [
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
        mk_dev(0, 0x51, "SPD-HUB-DDR5", leds=8),
    ])
    add("ene.detect", "detect_empty", [])
    add("ene.detect", "detect_leds_clamp_and_70_72_74", [
        mk_dev(0, 0x70, "AUDA0-ZERO-0000", leds=0),
        mk_dev(0, 0x72, "AUMA0-MAX-9999", leds=99),
        mk_dev(0, 0x74, NAME_71, leds=16),
        mk_dev(0, 0x76, NAME_73, leds=20),
        mk_dev(0, 0x77, "AUDA1-ONE-0000", leds=1),
    ])
    add("ene.detect", "detect_non_auda_names", [
        mk_dev(0, 0x70, "AUDB0-OTHER-0000", leds=4),
        mk_dev(0, 0x71, "SPD-HUB-DDR5", leds=4),
        mk_dev(0, 0x72, "auda0-lower-000", leds=4),
        mk_dev(0, 0x73, "AUDA", leds=4),
        mk_dev(0, 0x74, "AUMA123", leds=4),
        mk_dev(0, 0x75, "AUDA-", leds=4),
        mk_dev(0, 0x76, "AUMA", leds=4),
        mk_dev(0, 0x77, "AUDA0-E6K5-0101-EXTRA", leds=4),
    ])
    add("ene.detect", "detect_read_fault_name", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ], faults=[
        {"op": "read", "bus_port": 0, "addr": 0x71, "reg": 0x1005,
         "skip": 0, "rc": -5},
    ])
    add("ene.detect", "detect_read_fault_leds", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ], faults=[
        {"op": "read", "bus_port": 0, "addr": 0x73, "reg": 0x1C02,
         "skip": 0, "rc": -22},
    ])
    add("ene.detect", "detect_duplicate_addrs_across_buses", [
        mk_dev(0, 0x71, NAME_71, leds=8, colors=[1, 2, 3] * 8),
        mk_dev(1, 0x71, NAME_73, leds=4, colors=[4, 5, 6] * 4),
        mk_dev(1, 0x73, NAME_71, leds=2, colors=[7, 8, 9] * 2),
        mk_dev(0, 0x72, "AUDB0-OTHER-0000", leds=4),
    ])

    # ------------------------------------------------------------- apply --
    add("ene.apply", "apply_static_two_sticks", [
        mk_dev(0, 0x71, NAME_71, leds=8, mode=5, speed=4,
               colors=[255, 0, 0] * 8),
        mk_dev(0, 0x73, NAME_73, leds=4, mode=2, speed=1,
               colors=[10, 20, 30] * 4),
    ], effect="static", colors=[200, 100, 50], speed=3, brightness=50)
    add("ene.apply", "apply_breathing", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ], effect="breathing", colors=[10, 20, 30], speed=2, brightness=100)
    add("ene.apply", "apply_flash_one_stick", [
        mk_dev(0, 0x71, NAME_71, leds=8),
    ], effect="flash", colors=[10, 20, 30], speed=2, brightness=100)
    add("ene.apply", "apply_spectrum_multi_colors", [
        mk_dev(0, 0x71, NAME_71, leds=5),
    ], effect="spectrum", colors=[[255, 0, 0], [0, 255, 0], [0, 0, 255]],
        speed=1, brightness=100)
    add("ene.apply", "apply_rainbow_string_colors", [
        mk_dev(0, 0x71, NAME_71, leds=3),
    ], effect="rainbow", colors=["#ff0000", "#00ff00"], speed=4, brightness=100)
    add("ene.apply", "apply_off_effect", [
        mk_dev(0, 0x71, NAME_71, leds=8),
    ], effect="off", colors=[1, 2, 3], speed=0, brightness=0)
    add("ene.apply", "apply_trim_upper_effect", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect=" Static ", colors="#abcdef", speed=3, brightness=100)
    add("ene.apply", "apply_invalid_effect", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="bogus", colors=[1, 2, 3], speed=2, brightness=100)
    add("ene.apply", "apply_invalid_effect_empty", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="", colors=[1, 2, 3], speed=2, brightness=100)
    add("ene.apply", "apply_invalid_effect_quote", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="a'b", colors=[1, 2, 3], speed=2, brightness=100)
    add("ene.apply", "apply_colors_single_string", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors="#ff8000", speed=2, brightness=100)
    add("ene.apply", "apply_colors_none", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors=None, speed=2, brightness=100)
    add("ene.apply", "apply_colors_empty", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors=[], speed=2, brightness=100)
    add("ene.apply", "apply_colors_out_of_range", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors=[300, -20, 999], speed=2, brightness=100)
    add("ene.apply", "apply_clamp_low", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=[255, 255, 255] * 4),
    ], effect="static", colors=[255, 255, 255], speed=-5, brightness=-3)
    add("ene.apply", "apply_clamp_high", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=[255, 255, 255] * 4),
    ], effect="static", colors=[255, 255, 255], speed=99, brightness=250)
    add("ene.apply", "apply_no_devices", [],
        effect="static", colors=[1, 2, 3], speed=2, brightness=100)
    add("ene.apply", "apply_mid_write_error", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x73, "reg": 0x8162,
         "skip": 0, "rc": -5},
    ], effect="static", colors=[200, 100, 50], speed=3, brightness=50)
    add("ene.apply", "apply_unknown_0x75_untouched", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
    ], effect="static", colors=[1, 2, 3], speed=2, brightness=100)
    add("ene.apply", "apply_aa_color_allowed", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors=[0xAA, 0xAA, 0xAA], speed=0xAA, brightness=100)
    add("ene.forbidden_aa", "forbidden_aa_at_0x80a0", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], effect="static", colors=[1, 2, 3], speed=2, brightness=100)

    # --------------------------------------------------------------- off --
    add("ene.off", "off_two_sticks", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ])
    add("ene.off", "off_mid_write_error", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x73, NAME_73, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x73, "reg": 0x8021,
         "skip": 0, "rc": -22},
    ])
    add("ene.off", "off_no_devices", [])
    add("ene.off", "off_unknown_0x75", [
        mk_dev(0, 0x71, NAME_71, leds=8),
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
    ])

    # -------------------------------------------------------- read_state --
    add("ene.read_state", "read_state_direct0", [
        mk_dev(0, 0x71, NAME_71, leds=2, mode=5, speed=4, direction=2,
               direct=0, colors=[10, 20, 30, 40, 50, 60],
               direct_colors=[70, 80, 90, 100, 110, 120]),
    ])
    add("ene.read_state", "read_state_direct1_two_sticks", [
        mk_dev(0, 0x71, NAME_71, leds=2, mode=5, speed=4, direction=2,
               direct=1, colors=[10, 20, 30, 40, 50, 60],
               direct_colors=[70, 80, 90, 100, 110, 120]),
        mk_dev(0, 0x73, NAME_73, leds=4, mode=2, speed=1, direction=3,
               direct=0xAA, colors=raw_colors(4, 1, 7),
               direct_colors=raw_colors(4, 200, 5)),
    ])
    add("ene.read_state", "read_state_read_fault", [
        mk_dev(0, 0x71, NAME_71, leds=2),
    ], faults=[
        {"op": "read", "bus_port": 0, "addr": 0x71, "reg": 0x8161,
         "skip": 0, "rc": -5},
    ])
    add("ene.read_state", "read_state_read_fault_direct_colors", [
        mk_dev(0, 0x71, NAME_71, leds=2, direct=1,
               colors=[10, 20, 30, 40, 50, 60],
               direct_colors=[70, 80, 90, 100, 110, 120]),
    ], faults=[
        {"op": "read", "bus_port": 0, "addr": 0x71, "reg": 0x8102,
         "skip": 0, "rc": -19},
    ])
    add("ene.read_state", "read_state_no_devices", [])
    add("ene.read_state", "read_state_unknown_only", [
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
    ])

    # ----------------------------------------------------------- restore --
    round_devs = [
        mk_dev(0, 0x71, NAME_71, leds=4, mode=5, speed=4, direction=2,
               direct=1, colors=raw_colors(4, 3, 9),
               direct_colors=raw_colors(4, 120, 11)),
        mk_dev(0, 0x73, NAME_73, leds=2, mode=2, speed=1, direction=3,
               direct=0, colors=raw_colors(2, 50, 13)),
    ]
    st_round = capture_state(round_devs)
    add("ene.restore", "restore_roundtrip_two", round_devs,
        states=st_round)
    st_mod = copy.deepcopy(st_round)
    st_mod[0]["mode"] = 7
    st_mod[0]["speed"] = 0
    st_mod[0]["colors"] = [[1, 2, 3], [4, 5, 6]]
    if "direct_colors" in st_mod[0]:
        st_mod[0]["direct_colors"] = [[7, 8, 9]]
    st_mod[1]["direction"] = 0
    add("ene.restore", "restore_roundtrip_modified", round_devs,
        states=st_mod)
    add("ene.restore", "restore_empty_list", round_devs, states=[])
    add("ene.restore", "restore_none", round_devs, states=None)
    add("ene.restore", "restore_empty_dict", round_devs, states={})
    add("ene.restore", "restore_empty_string", round_devs, states="")
    add("ene.restore", "restore_missing_addr", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], states=[{
        "bus_port": 0, "addr": 0x75, "mode": 1, "speed": 2, "direct": 0,
        "direction": 0, "colors": [[1, 2, 3]],
    }])
    add("ene.restore", "restore_unique_addr_fallback", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=raw_colors(4, 1, 1)),
        mk_dev(1, 0x73, NAME_73, leds=4, colors=raw_colors(4, 100, 3)),
    ], states=[{
        "bus_port": 9, "addr": 0x73, "mode": 1, "speed": 2, "direct": 0,
        "direction": 0, "colors": [[11, 22, 33]],
    }])
    add("ene.restore", "restore_ambiguous_addr", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=raw_colors(4, 1, 1)),
        mk_dev(1, 0x71, NAME_73, leds=4, colors=raw_colors(4, 100, 3)),
    ], states=[{
        "bus_port": 9, "addr": 0x71, "mode": 1, "speed": 2, "direct": 0,
        "direction": 0, "colors": [[11, 22, 33]],
    }])
    add("ene.restore", "restore_exact_key_duplicate", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=raw_colors(4, 1, 1)),
        mk_dev(1, 0x71, NAME_73, leds=4, colors=raw_colors(4, 100, 3)),
    ], states=[{
        "bus_port": 1, "addr": 0x71, "mode": 1, "speed": 2, "direct": 0,
        "direction": 0, "colors": [[11, 22, 33]],
    }])
    add("ene.restore", "restore_color_cycle_and_direct_colors", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], states=[{
        "bus_port": 0, "addr": 0x71, "mode": 3, "speed": 4, "direct": 1,
        "direction": 2, "colors": [[10, 20, 30]],
        "direct_colors": [[40, 50, 60], [70, 80, 90]],
    }])
    add("ene.restore", "restore_direct_without_direct_colors", [
        mk_dev(0, 0x71, NAME_71, leds=2),
    ], states=[{
        "bus_port": 0, "addr": 0x71, "mode": 3, "speed": 4, "direct": 1,
        "direction": 2, "colors": [[10, 20, 30]],
    }])
    add("ene.restore", "restore_mid_write_error", [
        mk_dev(0, 0x71, NAME_71, leds=4, colors=raw_colors(4, 1, 1)),
        mk_dev(0, 0x73, NAME_73, leds=2, colors=raw_colors(2, 80, 3)),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x73, "reg": 0x80A0,
         "skip": 0, "rc": -121},
    ], states=[
        {"bus_port": 0, "addr": 0x71, "mode": 1, "speed": 2, "direct": 0,
         "direction": 0, "colors": [[1, 2, 3]]},
        {"bus_port": 0, "addr": 0x73, "mode": 4, "speed": 1, "direct": 0,
         "direction": 0, "colors": [[4, 5, 6]]},
    ])
    add("ene.restore", "restore_no_devices_nonempty", [],
        states=[{
            "bus_port": 0, "addr": 0x71, "mode": 1, "speed": 2,
            "direct": 0, "direction": 0, "colors": [[1, 2, 3]],
        }])

    # ------------------------------------------------------ test_pattern --
    tp_devs = [
        mk_dev(0, 0x71, NAME_71, leds=8, mode=5, speed=4, direction=0,
               direct=0, colors=[255, 0, 0] * 8),
        mk_dev(0, 0x73, NAME_73, leds=4, mode=2, speed=1, direction=3,
               direct=1, colors=[10, 20, 30] * 4,
               direct_colors=[40, 50, 60] * 4),
    ]
    add("ene.test_pattern", "test_pattern_two_sticks", tp_devs, seconds=3.0)
    add("ene.test_pattern", "test_pattern_negative_seconds", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], seconds=-2.5)
    add("ene.test_pattern", "test_pattern_nan_seconds", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], seconds=float("nan"))
    add("ene.test_pattern", "test_pattern_zero_seconds", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], seconds=0.0)
    add("ene.test_pattern", "test_pattern_no_devices", [], seconds=3.0)
    add("ene.test_pattern", "test_pattern_unknown_only", [
        mk_dev(0, 0x75, "XXXX-UNKNOWN-00", leds=8),
    ], seconds=3.0)
    add("ene.test_pattern", "test_pattern_apply_error_restores", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x71, "reg": 0x8161,
         "skip": 0, "rc": -5},
    ], seconds=3.0)
    add("ene.test_pattern", "test_pattern_restore_error", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x71, "reg": 0x8023,
         "skip": 0, "rc": -7},
    ], seconds=3.0)
    add("ene.test_pattern", "test_pattern_both_errors", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x71, "reg": 0x8023,
         "skip": 0, "rc": -7},
        {"op": "write", "bus_port": 0, "addr": 0x71, "reg": 0x8160,
         "skip": 0, "rc": -5},
    ], seconds=3.0)
    add("ene.test_pattern", "test_pattern_read_state_error", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], faults=[
        {"op": "read", "bus_port": 0, "addr": 0x71, "reg": 0x8021,
         "skip": 0, "rc": -5},
    ], seconds=3.0)
    add("ene.test_pattern", "test_pattern_apply_mid_error_restores", [
        mk_dev(0, 0x71, NAME_71, leds=4),
    ], faults=[
        {"op": "write", "bus_port": 0, "addr": 0x71, "reg": 0x8021,
         "skip": 0, "rc": -22},
    ], seconds=3.0)

    # -------------------------------------------- divergence 0x70..0x77 --
    for addr in (0x70, 0x72, 0x74):
        add_div("ene.apply", f"div_apply_0x{addr:02x}", [
            mk_dev(0, addr, NAME_71, leds=4),
        ], effect="static", colors=[255, 0, 0], speed=2, brightness=100)
    add_div("ene.off", "div_off_0x72", [
        mk_dev(0, 0x72, NAME_71, leds=4),
    ])
    div72 = [mk_dev(0, 0x72, NAME_71, leds=4)]
    add_div("ene.restore", "div_restore_0x72", div72,
            states=capture_state(div72))
    add_div("ene.test_pattern", "div_test_pattern_0x72", div72, seconds=3.0)

    return lines


# ===========================================================================
# Ca ngau nhien
# ===========================================================================
def _rand_name(rng):
    if rng.random() < 0.18:
        return rng.choice([
            "SPD-HUB-DDR5", "AUDB0-OTHER-0000", "auda0-lower-000",
            "XXXX-UNKNOWN-00", "AUD", "UDA0-NOPE-0000", "",
        ])
    prefix = rng.choice(["AUDA", "AUMA"])
    tail = "".join(rng.choice("0123456789ABCDEF-") for _ in range(rng.randrange(0, 12)))
    return prefix + tail


def _rand_dev(rng, port, addr, name=None):
    leds = rng.choice([0, 1, 2, 3, 4, 5, 8, 12, 16, 17, 20])
    mode = rng.choice([0, 1, 2, 3, 5, 7, 0xAA])
    speed = rng.randrange(0, 5)
    direct = rng.choice([0, 0, 0, 1, 2, 0xAA])
    direction = rng.choice([0, 1, 3, 0xAA])
    n = 3 * min(16, max(0, leds))
    colors = [rng.randrange(0, 256) for _ in range(n)]
    dcolors = [rng.randrange(0, 256) for _ in range(n)] if direct else []
    if name is None:
        name = _rand_name(rng)
    return mk_dev(port, addr, name, leds=leds, mode=mode, speed=speed,
                  direct=direct, direction=direction, colors=colors,
                  direct_colors=dcolors)


def _rand_devices(rng, fn, address_pool, allow_unknown=True, divergence=False):
    devs = []
    used = set()
    if divergence:
        addr = rng.choice([0x70, 0x72, 0x74])
        devs.append(_rand_dev(rng, rng.choice([0, 1]), addr, NAME_71))
        return devs
    if fn == "ene.detect":
        count = rng.choice([0, 1, 2, 3])
    else:
        count = rng.choice([0, 1, 1, 2, 2])
    for _ in range(count):
        port = rng.choice([0, 0, 1])
        addr = rng.choice(address_pool)
        if (port, addr) in used:
            continue
        used.add((port, addr))
        devs.append(_rand_dev(rng, port, addr))
    if allow_unknown and devs and rng.random() < 0.20:
        # them thiet bi ten la; co the trung (port, addr) voi thiet bi khac
        # -> chi them khi con cho trong.
        port = rng.choice([0, 1])
        free = [a for a in range(0x70, 0x78) if (port, a) not in used]
        if free:
            addr = rng.choice(free)
            used.add((port, addr))
            devs.append(_rand_dev(rng, port, addr, rng.choice(INVALID_NAMES)))
    # duplicate addr across buses (chi khi khong trung (port, addr))
    if fn != "ene.detect" and rng.random() < 0.15 and devs:
        port = 1 - int(devs[0]["bus_port"])
        addr = int(devs[0]["addr"])
        if (port, addr) not in used:
            used.add((port, addr))
            devs.append(_rand_dev(rng, port, addr))
    return devs


def _rand_faults(rng, fn, devices, allow_unsupported=False):
    if allow_unsupported:
        # Ca divergence chi so 0x70/0x72/0x74 voi ten hop le; khong cam loi
        # vao de Rust luon cham dung cho tu choi dia chi.
        return []
    valid = [d for d in devices
             if d["name"].startswith(("AUDA", "AUMA"))]
    if not valid:
        return []
    # uu tien thiet bi co the bi ghi (0x71/0x73) neu co
    pref = [d for d in valid if d["addr"] in (0x71, 0x73)]
    pool = pref or valid
    faults = []
    if fn in ("ene.apply", "ene.off", "ene.restore", "ene.test_pattern") \
            and rng.random() < 0.40:
        d = rng.choice(pool)
        reg = rng.choice([0x8160, 0x8161, 0x8162, 0x8163, 0x8020,
                          0x8021, 0x8022, 0x8023, 0x80A0, 0x8100, 0x8101])
        faults.append({
            "op": "write", "bus_port": int(d["bus_port"]),
            "addr": int(d["addr"]), "reg": reg,
            "skip": rng.choice([0, 0, 1, 2]),
            "rc": rng.choice([-5, -19, -22, -121]),
        })
    if fn in ("ene.detect", "ene.apply", "ene.off", "ene.read_state",
              "ene.restore", "ene.test_pattern") and rng.random() < 0.28:
        d = rng.choice(valid)
        if rng.random() < 0.5:
            reg = rng.choice([0x1000, 0x1001, 0x1005, 0x100F, 0x1C02])
        else:
            reg = rng.choice([0x8020, 0x8021, 0x8022, 0x8023, 0x8160,
                              0x8161, 0x8162, 0x8163, 0x8100, 0x8101, 0x8102])
        faults.append({
            "op": "read", "bus_port": int(d["bus_port"]),
            "addr": int(d["addr"]), "reg": reg,
            "skip": rng.choice([0, 0, 1, 2]),
            "rc": rng.choice([-5, -19, -22, -121]),
        })
    return faults


def _rand_colors(rng):
    kind = rng.randrange(6)
    if kind == 0:
        return None
    if kind == 1:
        return "#%06x" % rng.randrange(0, 1 << 24)
    if kind == 2:
        return [rng.randrange(-20, 300) for _ in range(3)]
    if kind == 3:
        return [[rng.randrange(-20, 300) for _ in range(3)]
                for _ in range(rng.randrange(0, 4))]
    if kind == 4:
        return ["#%06x" % rng.randrange(0, 1 << 24)
                for _ in range(rng.randrange(0, 4))]
    return []


def _rand_effect(rng):
    r = rng.random()
    if r < 0.12:
        return rng.choice(["bogus", "", "staticx", "off ", "0"])
    eff = rng.choice(EFFECTS)
    if rng.random() < 0.25:
        eff = " " + eff.upper() + " "
    return eff


def _mutate_state(rng, states):
    sts = copy.deepcopy(states)
    for st in sts:
        r = rng.random()
        if r < 0.35:
            st["mode"] = rng.choice([0, 1, 2, 5, 0xAA])
        if rng.random() < 0.35:
            st["speed"] = rng.randrange(0, 5)
        if rng.random() < 0.35:
            st["direction"] = rng.choice([0, 1, 3, 0xAA])
        if rng.random() < 0.35:
            st["direct"] = rng.choice([0, 1, 2, 0xAA])
        if rng.random() < 0.50:
            st["colors"] = [
                [rng.randrange(0, 256) for _ in range(3)]
                for _ in range(rng.randrange(0, 4))
            ]
        if "direct_colors" in st and rng.random() < 0.50:
            st["direct_colors"] = [
                [rng.randrange(0, 256) for _ in range(3)]
                for _ in range(rng.randrange(0, 4))
            ]
        if rng.random() < 0.15:
            st.pop("direct_colors", None)
        if rng.random() < 0.10:
            st["bus_port"] = rng.choice([0, 1, 7, 9])
    if rng.random() < 0.20:
        rng.shuffle(sts)
    if rng.random() < 0.15:
        sts = sts[:rng.randrange(0, len(sts) + 1)]
    return sts


def _rand_states(rng, devices):
    if not devices or rng.random() < 0.15:
        return rng.choice([[], [], [], None, {}, ""])
    valid = [d for d in devices if d["name"].startswith(("AUDA", "AUMA"))]
    if not valid:
        return rng.choice([[], [], [{
            "bus_port": 0, "addr": 0x75, "mode": 1, "speed": 2,
            "direct": 0, "direction": 0, "colors": [[1, 2, 3]],
        }]])
    states = capture_state(devices)
    if rng.random() < 0.70:
        states = _mutate_state(rng, states)
    if rng.random() < 0.15:
        # state cho dia chi khong co -> loi khong tim thay
        states = [{
            "bus_port": rng.choice([0, 1]), "addr": 0x76,
            "mode": 1, "speed": 2, "direct": 0, "direction": 0,
            "colors": [[1, 2, 3]],
        }]
    return states


def _rand_seconds(rng):
    if rng.random() < 0.08:
        return float("nan")
    return rng.choice([-5.0, -1.0, -0.25, 0.0, 0.5, 1.0, 2.5, 3.0, 4.0])


def random_lines(seed, count=48):
    rng = random.Random(seed)
    lines = []
    for i in range(count):
        fn = FUNCS[i % len(FUNCS)]
        div = (rng.random() < 0.10 and fn in (
            "ene.apply", "ene.off", "ene.restore", "ene.test_pattern"))
        if div:
            devs = _rand_devices(rng, fn, [0x71, 0x73], divergence=True)
        elif fn == "ene.detect":
            devs = _rand_devices(rng, fn, list(range(0x70, 0x78)))
        else:
            devs = _rand_devices(rng, fn, [0x71, 0x73])
        faults = _rand_faults(rng, fn, devs, allow_unsupported=div)
        params = {}
        if fn == "ene.apply":
            params = {
                "effect": _rand_effect(rng),
                "colors": _rand_colors(rng),
                "speed": rng.choice([-5, -1, 0, 1, 2, 3, 4, 5, 99]),
                "brightness": rng.choice([-10, -1, 0, 10, 25, 50, 100, 150]),
            }
        elif fn == "ene.restore":
            if div:
                states = capture_state(devs)
                if rng.random() < 0.50:
                    states = _mutate_state(rng, states)
                params = {"states": states}
            else:
                params = {"states": _rand_states(rng, devs)}
        elif fn == "ene.test_pattern":
            params = {"seconds": _rand_seconds(rng)}
        name = f"r{seed}_{i:02d}_{fn.split('.')[1]}"
        lines.append(run_case(fn, name, devs, faults,
                              rust_expect_reject=div, **params))
    return lines


def main(argv=None):
    ap = argparse.ArgumentParser(description="Astryx - ghi parity LED RAM ENE")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", default=os.path.join(ROOT, "parity", "dev_ene.jsonl"))
    ap.add_argument("--random-count", type=int, default=48)
    args = ap.parse_args(argv)

    lines = fixed_lines() + random_lines(args.seed, args.random_count)
    text = "".join(
        json.dumps(line, ensure_ascii=False, separators=(",", ":")) + "\n"
        for line in lines
    )
    out_dir = os.path.dirname(os.path.abspath(args.out))
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"da ghi {len(lines)} dong vao {args.out} (seed={args.seed})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
