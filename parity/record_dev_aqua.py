#!/usr/bin/env python3
"""Ghi hanh vi Aqua Computer (D5 NEXT + LEAKSHIELD) cho parity.

Chay lop Python that `aqua_ctl.AquaManager` + `aqua_d5next` + `aqua_leakshield`
voi HID gia va dong ho gia; ghi lai moi thao tac HID (enumerate/open/get/
send/write/close) kem ket qua, ket qua tung lenh `AquaManager`, mix sleep,
va noi dung thu muc sao luu sau moi lenh.

Cung seed -> cung file JSONL tung byte: TZ=UTC0, gio co dinh (clock_start),
file sao luu co mtime = gio dong ho gia. Cac ca co dinh luon co mat; ngoai ra
sinh them ca ngau nhien tu `random.Random(seed)` (cung seed -> cung file).
"""
from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import struct
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import aqua_ctl as A  # noqa: E402
import aqua_d5next  # noqa: E402
import aqua_leakshield  # noqa: E402

SEED = 1
TS = 1_766_000_040.0          # :00 giay, UTC 2025-12-17 19:34
OMIT = object()


# ---------------------------------------------------------------- encode --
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
    if isinstance(v, (list, tuple)):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        return {str(k): enc(x) for k, x in v.items()}
    if v is None or isinstance(v, (int, str)):
        return v
    raise TypeError(f"enc: {type(v)!r}")


def pyval(v):
    """Nguoc lai enc cho tham so dua vao lop Python (marker so / bytes)."""
    if isinstance(v, dict):
        if set(v) == {"$f"}:
            name = v["$f"]
            if name == "nan":
                return float("nan")
            if name == "inf":
                return float("inf")
            if name == "-inf":
                return float("-inf")
            if name == "-0.0":
                return -0.0
        if set(v) == {"$b"}:
            return bytes.fromhex(v["$b"])
        return {k: pyval(x) for k, x in v.items()}
    if isinstance(v, list):
        return [pyval(x) for x in v]
    return v


def normalize_text(s: str, cfg_dir: str) -> str:
    return s.replace(cfg_dir, "<CFG>")


def normalize(v, cfg_dir: str):
    if isinstance(v, str):
        return normalize_text(v, cfg_dir)
    if isinstance(v, list):
        return [normalize(x, cfg_dir) for x in v]
    if isinstance(v, dict):
        return {k: normalize(x, cfg_dir) for k, x in v.items()}
    return v


# ---------------------------------------------------------------- mau report --
def _put(buf, off, val):
    struct.pack_into(">H", buf, off, int(val))


def _rgb(effect, device="d5", colors=None, params=None, flags=None):
    spec = A._EFFECTS[effect]
    rgb = {"effect": effect, "params": dict(params or {}), "flags": dict(flags or {})}
    if colors is not None:
        rgb["colors"] = list(colors)
    else:
        rgb["colors"] = list(spec["defaults"])
    if effect == "colorswitch":
        n = len(rgb["colors"])
        rgb["params"] = {"limit1": 30} if n >= 2 else {}
    return rgb


def make_d5_report(pump_max=85.0):
    r = bytearray(809)
    r[0] = A.CFG_REPORT_ID
    base = A.CH_BASE["pump"]
    r[base] = 0
    _put(r, base + 1, 7000)
    _put(r, base + 3, 0)
    for i in range(16):
        _put(r, base + 0x15 + 2 * i, (20 + i) * 100)
        _put(r, base + 0x35 + 2 * i, (30 + i * 2) * 100)
    _put(r, 0x39, 2000)
    _put(r, 0x3B, int(round(pump_max * 100)))
    _put(r, 0x3D, 10000)
    base = A.CH_BASE["fan"]
    r[base] = 0
    _put(r, base + 1, 6000)
    _put(r, base + 3, 1)
    for i in range(16):
        _put(r, base + 0x15 + 2 * i, (20 + i) * 100)
        _put(r, base + 0x35 + 2 * i, i * 500)
    _put(r, 0x30, 0)
    _put(r, 0x32, 10000)
    _put(r, 0x34, 10000)
    r[237] = 191
    r[239] = 0x00
    ring = A.encode_rgb_block(bytearray(67), "d5",
                              _rgb("breathing", colors=["#ff0000"]))
    header = A.encode_rgb_block(bytearray(67), "d5",
                                _rgb("single", colors=["#0000ff"]))
    r[A.RGB_OFF[("d5", "ring")]:A.RGB_OFF[("d5", "ring")] + 67] = ring
    r[A.RGB_OFF[("d5", "header")]:A.RGB_OFF[("d5", "header")] + 67] = header
    A.set_report_crc(r)
    return r


def make_leak_report():
    r = bytearray(750)
    r[0] = A.CFG_REPORT_ID
    r[571] = 128
    r[573] = 0x01
    ring = A.encode_rgb_block(bytearray(67), "leak", _rgb("rainbow"))
    r[A.RGB_OFF[("leak", "ring")]:A.RGB_OFF[("leak", "ring")] + 67] = ring
    A.set_report_crc(r)
    return r


def make_input_d5():
    buf = bytearray(162)
    buf[0] = 1
    _put(buf, 0x0D, 1027)
    struct.pack_into(">I", buf, 0x18, 488)
    _put(buf, 0x37, 1163)
    _put(buf, 0x39, 460)
    _put(buf, 0x57, 2838)
    _put(buf, 0x59, 0)
    base = 0x6C
    _put(buf, base + 0, 7000)
    _put(buf, base + 2, 1160)
    _put(buf, base + 4, 1231)
    _put(buf, base + 6, 1431)
    _put(buf, base + 8, 4046)
    base = 0x5F
    _put(buf, base + 0, 7000)
    _put(buf, base + 2, 1160)
    _put(buf, base + 4, 0)
    _put(buf, base + 6, 0)
    _put(buf, base + 8, 0)
    return bytes(buf)


def make_input_leak():
    buf = bytearray(512)
    buf[0] = 1
    struct.pack_into(">H", buf, 285, 1000)
    struct.pack_into(">H", buf, 265, 2500)
    struct.pack_into(">h", buf, 285, 1000)
    struct.pack_into(">H", buf, 101, 3000)
    return bytes(buf)


def curve(temps=None, pcts=None):
    temps = list(temps) if temps is not None else [20.0 + i * 2 for i in range(16)]
    pcts = list(pcts) if pcts is not None else [20.0 + i * 4 for i in range(16)]
    return [[temps[i], pcts[i]] for i in range(16)]


# ---------------------------------------------------------------- live --
def live_empty(connected=False):
    d5 = aqua_d5next.empty_snapshot(connected)
    d5["ts"] = TS
    leak = aqua_leakshield.empty_snapshot(connected)
    leak["ts"] = TS
    return {"d5": d5, "leak": leak, "aquasuite": False}


def live_sample():
    lv = live_empty(True)
    lv["d5"]["coolant"] = 31.25
    lv["d5"]["pump"]["pct"] = 70.0
    lv["leak"]["pressure_mbar"] = 1000.0
    return lv


LIVE0 = live_empty(False)
LIVE1 = live_sample()


# ---------------------------------------------------------------- HID gia --
class FakeHidError(OSError):
    def __init__(self, msg, kind="other"):
        super().__init__(msg)
        self.kind = kind


class FakeDev:
    def __init__(self, spec):
        self.spec = spec
        self.path = spec["path"]
        self.vid = int(spec["vid"])
        self.pid = int(spec["pid"])
        self.length = int(spec["length"])
        self.report = bytearray.fromhex(spec["report"])
        self.open_script = list(spec.get("open_script") or [])
        self.get_script = list(spec.get("get_script") or [])
        self.send_script = list(spec.get("send_script") or [])
        self.write_script = list(spec.get("write_script") or [])
        self.drop_write = bool(spec.get("drop_write", False))

    def info(self):
        s = self.spec
        return {
            "path": s["path"],
            "vid": int(s["vid"]),
            "pid": int(s["pid"]),
            "interface_number": int(s.get("interface_number", 1)),
            "usage_page": int(s.get("usage_page", A.USAGE_PAGE)),
            "usage": int(s.get("usage", 0)),
            "product": str(s.get("product", "")),
            "serial": str(s.get("serial", "")),
        }

    def kind_key(self):
        return "d5next" if self.pid == A.D5_PID else "leakshield"


class FakeHandle:
    def __init__(self, hid):
        self.hid = hid
        self.dev = None

    def open_path(self, path):
        dev = self.hid.by_path.get(path)
        if dev is None:
            msg = f"không thấy thiết bị HID {path}"
            res = {"err": "not_found", "msg": msg}
            self.hid.ops.append({"op": "open", "path": path,
                                 "kind": "?", "result": res})
            raise FakeHidError(msg, "not_found")
        entry = dev.open_script.pop(0) if dev.open_script else "ok"
        if entry == "ok" or (isinstance(entry, dict) and entry.get("ok")):
            self.dev = dev
            self.hid.ops.append({"op": "open", "path": path,
                                 "kind": dev.kind_key(),
                                 "result": {"ok": True}})
            return
        if not isinstance(entry, dict):
            raise AssertionError(f"open_script la: {entry!r}")
        msg = str(entry.get("msg", ""))
        kind = str(entry.get("err", "other"))
        self.hid.ops.append({"op": "open", "path": path,
                             "kind": dev.kind_key(),
                             "result": {"err": kind, "msg": msg}})
        raise FakeHidError(msg, kind)

    def close(self):
        if self.dev is not None:
            self.hid.ops.append({"op": "close", "path": self.dev.path})
            self.dev = None

    def get_feature_report(self, rid, length):
        dev = self.dev
        if dev is None:
            raise FakeHidError("chưa mở thiết bị")
        entry = dev.get_script.pop(0) if dev.get_script else "ok"
        if isinstance(entry, dict) and "err" in entry:
            msg = str(entry.get("err", ""))
            kind = str(entry.get("kind", "other"))
            self.hid.ops.append({"op": "get", "rid": rid, "len": length,
                                 "result": {"err": kind, "msg": msg}})
            raise FakeHidError(msg, kind)
        if entry == "ok":
            raw = bytes(dev.report)
        elif entry == "corrupt":
            tmp = bytearray(dev.report)
            tmp[-1] ^= 0xFF
            raw = bytes(tmp)
        elif entry == "empty":
            raw = b""
        elif isinstance(entry, dict) and "b" in entry:
            raw = bytes.fromhex(entry["b"])
        else:
            raise AssertionError(f"get_script la: {entry!r}")
        self.hid.ops.append({"op": "get", "rid": rid, "len": length,
                             "result": {"ok": {"$b": raw.hex()}}})
        return list(raw)

    def send_feature_report(self, data):
        data = bytes(data)
        dev = self.dev
        if dev is None:
            raise FakeHidError("chưa mở thiết bị")
        entry = dev.send_script.pop(0) if dev.send_script else "ok"
        if isinstance(entry, dict) and "err" in entry:
            msg = str(entry.get("err", ""))
            kind = str(entry.get("kind", "other"))
            res = {"err": kind, "msg": msg}
            self.hid.ops.append({"op": "send", "data": {"$b": data.hex()},
                                 "result": res})
            raise FakeHidError(msg, kind)
        if entry == "drop":
            res = {"ok": len(data)}
        elif entry == "ok":
            if data == A.SAVE_REPORT:
                res = {"ok": len(data)}
            elif (len(data) != dev.length or data[0] != A.CFG_REPORT_ID
                  or not A.report_crc_ok(data)):
                res = {"ok": -1}
            else:
                if not dev.drop_write:
                    dev.report = bytearray(data)
                res = {"ok": len(data)}
        else:
            raise AssertionError(f"send_script la: {entry!r}")
        if isinstance(res.get("ok"), int) and res["ok"] < 0:
            raise AssertionError("khong ho tro ket qua am trong parity")
        self.hid.ops.append({"op": "send", "data": {"$b": data.hex()},
                             "result": res})
        return res["ok"]

    def write(self, data):
        data = bytes(data)
        dev = self.dev
        if dev is None:
            raise FakeHidError("chưa mở thiết bị")
        entry = dev.write_script.pop(0) if dev.write_script else "ok"
        if isinstance(entry, dict) and "err" in entry:
            msg = str(entry.get("err", ""))
            kind = str(entry.get("kind", "other"))
            res = {"err": kind, "msg": msg}
            self.hid.ops.append({"op": "write", "data": {"$b": data.hex()},
                                 "result": res})
            raise FakeHidError(msg, kind)
        if entry == "ok":
            if data == A.SAVE_REPORT:
                res = {"ok": len(data)}
            else:
                res = {"ok": -1}
        elif entry == "drop":
            res = {"ok": len(data)}
        else:
            raise AssertionError(f"write_script la: {entry!r}")
        if isinstance(res.get("ok"), int) and res["ok"] < 0:
            raise AssertionError("khong ho tro ket qua am trong parity")
        self.hid.ops.append({"op": "write", "data": {"$b": data.hex()},
                             "result": res})
        return res["ok"]


class FakeHid:
    def __init__(self, scenario, ops):
        self.scenario = scenario
        self.ops = ops
        self.devices = [FakeDev(s) for s in scenario.get("devices", [])]
        self.by_path = {d.path: d for d in self.devices}
        self.enum_script = list(scenario.get("enumerate_script") or [])
        self.enum_error = scenario.get("enumerate_error")

    def enumerate(self, vid, pid):
        if self.enum_error:
            entry = self.enum_error
        elif self.enum_script:
            entry = self.enum_script.pop(0)
        else:
            entry = None
        if isinstance(entry, dict) and "err" in entry:
            msg = str(entry.get("msg", ""))
            kind = str(entry.get("err", "other"))
            self.ops.append({"op": "enumerate", "vid": vid, "pid": pid,
                             "result": {"err": kind, "msg": msg}})
            raise FakeHidError(msg, kind)
        if entry is None:
            chosen = [d for d in self.devices if d.vid == vid and d.pid == pid]
        else:
            chosen = [self.by_path[p] for p in entry.get("devices", [])
                      if p in self.by_path]
        infos = [d.info() for d in chosen]
        self.ops.append({"op": "enumerate", "vid": vid, "pid": pid,
                         "result": {"ok": {"devices": infos}}})
        return infos

    def device(self):
        return FakeHandle(self)


# ---------------------------------------------------------------- dong ho gia --
class FakeClock:
    def __init__(self, start):
        self.wall = float(start)
        self.mono = 0.0
        self.sleeps = []

    def sleep(self, seconds):
        s = float(seconds)
        self.wall += s
        self.mono += s
        self.sleeps.append(s)

    def monotonic(self):
        return self.mono


class RecMgr(A.AquaManager):
    """AquaManager that dat mtime ban sao luu moi tao = gio dong ho gia."""

    def __init__(self, fake_clock, **kw):
        self._fake_clock = fake_clock
        super().__init__(**kw)

    def _ensure_backup(self, device, report):
        path = self._backup_path(device)
        existed = os.path.exists(path)
        super()._ensure_backup(device, report)
        if not existed and os.path.isfile(path):
            t = self._fake_clock.wall
            os.utime(path, (t, t))


# ---------------------------------------------------------------- scenario --
SCENARIOS = []
NAMES = set()


def D5(report=None, **kw):
    rep = make_d5_report() if report is None else bytearray(report)
    s = {
        "path": "fake-d5",
        "vid": A.VID,
        "pid": A.D5_PID,
        "interface_number": A.INTERFACE,
        "usage_page": A.USAGE_PAGE,
        "usage": 0,
        "product": "D5 NEXT",
        "serial": "FAKE-D5",
        "length": len(rep),
        "report": bytes(rep).hex(),
        "open_script": [],
        "get_script": [],
        "send_script": [],
        "write_script": [],
        "drop_write": False,
    }
    s.update(kw)
    return s


def LEAK(report=None, **kw):
    rep = make_leak_report() if report is None else bytearray(report)
    s = {
        "path": "fake-leak",
        "vid": A.VID,
        "pid": A.LEAK_PID,
        "interface_number": A.INTERFACE,
        "usage_page": A.USAGE_PAGE,
        "usage": 0,
        "product": "LEAKSHIELD",
        "serial": "FAKE-LEAK",
        "length": len(rep),
        "report": bytes(rep).hex(),
        "open_script": [],
        "get_script": [],
        "send_script": [],
        "write_script": [],
        "drop_write": False,
    }
    s.update(kw)
    return s


def add(name, calls, devices="both", files=None, enum=None, clock=TS, tz=0,
        random_case=False):
    if name in NAMES:
        raise AssertionError(f"trung ten case: {name}")
    NAMES.add(name)
    if devices == "both":
        devs = [D5(), LEAK()]
    elif devices is None:
        devs = []
    else:
        devs = devices
    scen = {
        "name": name,
        "clock": float(clock),
        "tz_offset": int(tz),
        "devices": devs,
        "files": dict(files or {}),
        "enumerate_script": list(enum or []),
        "calls": calls,
    }
    if random_case:
        scen["random"] = True
    SCENARIOS.append(scen)


def C_info(refresh=False, live=LIVE0):
    return {"m": "info", "refresh": bool(refresh), "live": live}


def C_channel(channel, patch):
    return {"m": "set_channel", "channel": channel, "patch": patch}


def C_light(device, patch):
    return {"m": "set_light", "device": device, "patch": patch}


def C_rgb(device, zone, rgb):
    return {"m": "set_rgb", "device": device, "zone": zone, "rgb": rgb}


def C_restore(device):
    return {"m": "restore", "device": device}


# ---------------------------------------------------------------- case: info --
def build_info_cases():
    add("info_both_ok", [C_info()])
    add("info_cached_second", [C_info(), C_info(), C_info(live=LIVE1)])
    add("info_refresh_rereads", [C_info(), C_info(True)])

    add("info_d5_missing", [C_info()],
        enum=[{"devices": []}])
    add("info_leak_missing", [C_info()],
        enum=[{"devices": ["fake-d5"]}, {"devices": []}])
    add("info_d5_enumerate_error", [C_info()],
        enum=[{"err": "other", "msg": "fake enumerate error"}])
    add("info_leak_enumerate_error", [C_info()],
        enum=[{"devices": ["fake-d5"]},
              {"err": "busy", "msg": "fake enum busy"}])
    add("info_no_devices", [C_info()], devices=None)

    add("info_open_busy_d5", [C_info()],
        devices=[D5(open_script=[{"err": "busy", "msg": "bị giữ"}]), LEAK()])
    add("info_open_all_fail_two_candidates", [C_info()],
        devices=[D5(path="fake-d5a", open_script=[{"err": "busy", "msg": "hết cổng"}]),
                 D5(path="fake-d5b", interface_number=2,
                    open_script=[{"err": "gone", "msg": "mất dây"}]),
                 LEAK()])
    add("info_open_second_candidate", [C_info()],
        devices=[D5(path="fake-d5a",
                    open_script=[{"err": "busy", "msg": "bận"}]),
                 D5(path="fake-d5b"),
                 LEAK()])

    add("info_d5_corrupt_crc_all", [C_info()],
        devices=[D5(get_script=["corrupt"] * 5), LEAK()])
    add("info_d5_short_then_ok", [C_info()],
        devices=[D5(get_script=[{"b": make_d5_report()[:10].hex()}, "ok"]),
                 LEAK()])
    add("info_d5_wrong_id_then_ok", [C_info()],
        devices=[D5(get_script=[{"b": (b"\x02" + bytes(make_d5_report())[1:]).hex()},
                                "ok"]),
                 LEAK()])
    add("info_d5_empty_then_ok", [C_info()],
        devices=[D5(get_script=["empty", "ok"]), LEAK()])
    add("info_d5_read_err_then_ok", [C_info()],
        devices=[D5(get_script=[{"err": "fake get error"}, "ok"]), LEAK()])
    add("info_d5_read_err_all", [C_info()],
        devices=[D5(get_script=[{"err": "fake get error"}] * 5), LEAK()])
    add("info_leak_short_then_ok", [C_info()],
        devices=[D5(), LEAK(get_script=[{"b": "00112233"}, "ok"])])
    add("info_leak_corrupt_crc_all", [C_info()],
        devices=[D5(), LEAK(get_script=["corrupt"] * 5)])
    add("info_both_bad", [C_info()],
        devices=[D5(get_script=["corrupt"] * 5),
                 LEAK(get_script=["empty"] * 5)])

    rep = make_d5_report()
    rep[A.RGB_OFF[("d5", "ring")]] = 0x7F
    A.set_report_crc(rep)
    lrep = make_leak_report()
    lrep[573] = 0x03
    A.set_report_crc(lrep)
    add("info_unknown_effect", [C_info()],
        devices=[D5(report=rep), LEAK(report=lrep)])

    add("info_with_preexisting_backup", [C_info()],
        files={"aqua_backup/d5next_original.bin": make_d5_report().hex()})
    add("info_live_passthrough", [C_info(live=LIVE1)])

    add("info_refresh_fail_keeps_cache",
        [C_info(), C_info(True), C_info()],
        devices=[D5(get_script=["ok"] + ["corrupt"] * 5), LEAK()])

    add("info_cache_after_write",
        [C_light("d5", {"brightness": 60}), C_info()])


# ---------------------------------------------------------------- case: light --
def build_light_cases():
    add("light_d5_brightness_50", [C_light("d5", {"brightness": 50})])
    add("light_d5_brightness_0", [C_light("d5", {"brightness": 0})])
    add("light_d5_brightness_100", [C_light("d5", {"brightness": 100})])
    add("light_d5_brightness_33", [C_light("d5", {"brightness": 33})])
    add("light_d5_on_false", [C_light("d5", {"on": False})])
    add("light_d5_on_true_no_change", [C_light("d5", {"on": True})])
    add("light_d5_on_false_then_true",
        [C_light("d5", {"on": False}), C_light("d5", {"on": True})])
    add("light_d5_brightness_on_false",
        [C_light("d5", {"brightness": 20, "on": False})])

    add("light_leak_brightness_25", [C_light("leak", {"brightness": 25})])
    add("light_leak_brightness_0", [C_light("leak", {"brightness": 0})])
    add("light_leak_brightness_100", [C_light("leak", {"brightness": 100})])
    add("light_leak_brightness_40", [C_light("leak", {"brightness": 40})])

    base = make_leak_report()
    lrep = bytearray(base)
    lrep[573] = 0xA5
    A.set_report_crc(lrep)
    add("light_leak_on_false_keeps_bits",
        [C_light("leak", {"on": False})],
        devices=[D5(), LEAK(report=lrep)])
    lrep2 = bytearray(base)
    lrep2[573] = 0xA7
    A.set_report_crc(lrep2)
    add("light_leak_on_true_keeps_bits",
        [C_light("leak", {"on": True})],
        devices=[D5(), LEAK(report=lrep2)])
    lrep3 = bytearray(base)
    lrep3[573] = 0xA5
    A.set_report_crc(lrep3)
    add("light_leak_on_true_no_change",
        [C_light("leak", {"on": True})],
        devices=[D5(), LEAK(report=lrep3)])

    bad_patches = [
        {"brightness": -1}, {"brightness": 101}, {"brightness": 100.4},
        {"brightness": {"$f": "nan"}}, {"brightness": {"$f": "inf"}},
        {"brightness": {"$f": "-inf"}}, {"brightness": True},
        {"brightness": "abc"}, {"brightness": None}, {"brightness": []},
        {"on": 1}, {"on": "true"}, {"on": None}, {},
        None, "x", 5, [],
    ]
    add("light_invalid_patches_d5",
        [C_light("d5", p) for p in bad_patches])
    add("light_invalid_patches_leak",
        [C_light("leak", p) for p in bad_patches[:10]])
    add("light_invalid_device",
        [C_light("bogus", {"on": True}), C_light(None, {"on": True}),
         C_light([], {"on": True}), C_light(3, {"on": True}),
         C_light({"x": 1}, {"brightness": 50})])

    add("light_d5_with_existing_backup_keeps_it",
        [C_light("d5", {"brightness": 60})],
        files={"aqua_backup/d5next_original.bin": b"\xde\xad\xbe\xef".hex()})
    add("light_leak_with_existing_backup_keeps_it",
        [C_light("leak", {"brightness": 60})],
        files={"aqua_backup/leakshield_original.bin": b"\x00\x01\x02".hex()})

    add("light_d5_backup_dir_is_file",
        [C_light("d5", {"brightness": 50})],
        files={"aqua_backup": "00ff"})
    add("light_leak_backup_dir_is_file",
        [C_light("leak", {"brightness": 50})],
        files={"aqua_backup": "00ff"})

    add("light_d5_read_all_corrupt",
        [C_light("d5", {"brightness": 50})],
        devices=[D5(get_script=["corrupt"] * 5), LEAK()])
    add("light_d5_send_error",
        [C_light("d5", {"brightness": 50})],
        devices=[D5(send_script=[{"err": "fake send error"}]), LEAK()])
    add("light_d5_save_error",
        [C_light("d5", {"brightness": 50}), C_info()],
        devices=[D5(send_script=["ok", {"err": "fake save error"}]), LEAK()])
    add("light_d5_readback_mismatch",
        [C_light("d5", {"brightness": 50}), C_info()],
        devices=[D5(send_script=["drop"]), LEAK()])
    add("light_d5_send_timeout_error",
        [C_light("d5", {"brightness": 50})],
        devices=[D5(send_script=[{"err": "Hết thời gian chờ thiết bị",
                                  "kind": "timeout"}]), LEAK()])
    add("light_leak_write_error",
        [C_light("leak", {"brightness": 25})],
        devices=[D5(), LEAK(write_script=[{"err": "fake write error"}])])
    add("light_d5_two_calls_and_info",
        [C_light("d5", {"brightness": 50}),
         C_light("d5", {"brightness": 60}),
         C_info()])
    add("light_d5_after_leak",
        [C_light("leak", {"brightness": 25}),
         C_light("d5", {"brightness": 25})])


# ---------------------------------------------------------------- case: channel --
def build_channel_cases():
    add("channel_pump_manual_50", [C_channel("pump", {"mode": "manual", "pct": 50})])
    add("channel_pump_manual_20", [C_channel("pump", {"mode": "manual", "pct": 20})])
    add("channel_pump_manual_20_float",
        [C_channel("pump", {"mode": "manual", "pct": 20.0})])
    add("channel_pump_manual_85", [C_channel("pump", {"mode": "manual", "pct": 85})])
    add("channel_pump_manual_85_float",
        [C_channel("pump", {"mode": "manual", "pct": 85.0})])
    add("channel_pump_manual_str",
        [C_channel("pump", {"mode": "manual", "pct": "65"})])
    add("channel_pump_manual_low_err",
        [C_channel("pump", {"mode": "manual", "pct": 10}),
         C_channel("pump", {"mode": "manual", "pct": 19.99})])
    add("channel_pump_manual_high_err",
        [C_channel("pump", {"mode": "manual", "pct": 85.01}),
         C_channel("pump", {"mode": "manual", "pct": 90}),
         C_channel("pump", {"mode": "manual", "pct": 100.1})])

    bad_pcts = [{"$f": "nan"}, {"$f": "inf"}, {"$f": "-inf"}, True, False,
                "abc", None, [], {}, "1_0", " 50 "]
    add("channel_pump_invalid_values",
        [C_channel("pump", {"mode": "manual", "pct": p}) for p in bad_pcts])

    rep30 = make_d5_report()
    _put(rep30, 0x39, 3000)
    A.set_report_crc(rep30)
    add("channel_pump_device_min_30",
        [C_channel("pump", {"mode": "manual", "pct": 25}),
         C_channel("pump", {"mode": "manual", "pct": 30})],
        devices=[D5(report=rep30), LEAK()])

    rep40 = make_d5_report()
    _put(rep40, 0x39, 4000)
    _put(rep40, 0x3B, 7000)
    A.set_report_crc(rep40)
    add("channel_pump_device_min_40_max_70",
        [C_channel("pump", {"mode": "manual", "pct": 35}),
         C_channel("pump", {"mode": "manual", "pct": 70}),
         C_channel("pump", {"mode": "manual", "pct": 71})],
        devices=[D5(report=rep40), LEAK()])

    add("channel_fan_manual_0", [C_channel("fan", {"mode": "manual", "pct": 0})])
    add("channel_fan_manual_50", [C_channel("fan", {"mode": "manual", "pct": 50})])
    add("channel_fan_manual_100", [C_channel("fan", {"mode": "manual", "pct": 100})])
    add("channel_fan_manual_0_float",
        [C_channel("fan", {"mode": "manual", "pct": 0.0})])
    add("channel_fan_invalid_values",
        [C_channel("fan", {"mode": "manual", "pct": p})
         for p in [-1, 100.01, {"$f": "nan"}, True, "x", None]])

    add("channel_invalid_names",
        [C_channel(ch, {"mode": "manual", "pct": 50})
         for ch in ("bogus", "", None, "cpu", 1, [])])
    add("channel_invalid_patches",
        [C_channel("fan", p)
         for p in ({}, {"mode": "pid"}, {"mode": "other"}, "manual", None, [],
                   {"mode": "manual"}, {"mode": "curve"},
                   {"mode": "curve", "curve": "x"})])

    c_pump = curve([20.0 + i * 2 for i in range(16)],
                   [20.0 + i * 4 for i in range(16)])
    add("channel_pump_curve_valid",
        [C_channel("pump", {"mode": "curve", "curve": c_pump})])
    c_fan = curve([20.0 + i * 2 for i in range(16)],
                  [i * 6.0 for i in range(16)])
    add("channel_fan_curve_valid",
        [C_channel("fan", {"mode": "curve", "curve": c_fan})])
    add("channel_pump_curve_then_manual",
        [C_channel("pump", {"mode": "curve", "curve": c_pump}),
         C_channel("pump", {"mode": "manual", "pct": 40})])

    base_temps = [20.0 + i * 2 for i in range(16)]
    base_pcts = [20.0 + i * 4 for i in range(16)]
    bad_curves = []
    bad_curves.append(curve(base_temps, base_pcts)[:15])
    bad_curves.append(curve(base_temps, base_pcts) + [[52.0, 90.0]])
    t = list(base_temps); t[5] = t[4] + 0.05
    bad_curves.append(curve(t, base_pcts))
    t = list(base_temps); t[5] = t[4]
    bad_curves.append(curve(t, base_pcts))
    t = list(base_temps); t[2] = t[3] + 1
    bad_curves.append(curve(t, base_pcts))
    t = list(base_temps); t[0] = 9.9
    bad_curves.append(curve(t, base_pcts))
    t = list(base_temps); t[-1] = 60.1
    bad_curves.append(curve(t, base_pcts))
    p = list(base_pcts); p[7] = p[6] - 1
    bad_curves.append(curve(base_temps, p))
    p = list(base_pcts); p[3] = 100.5
    bad_curves.append(curve(base_temps, p))
    p = list(base_pcts); p[0] = -0.5
    bad_curves.append(curve(base_temps, p))
    p = list(base_pcts); p[0] = 19.0
    bad_curves.append(curve(base_temps, p))
    p = list(base_pcts); p[-1] = 59.0
    bad_curves.append(curve(base_temps, p))
    bad_curves.append([[20.0, 30.0, 40.0]] * 16)
    bad_curves.append([20.0] * 16)
    bad_curves.append([["a", 20]] * 16)
    bad_curves.append([["x", 1]] * 16)
    bad_curves.append([[{"$f": "nan"}, 20]] * 16)
    bad_curves.append([[20.0, True]] * 16)
    bad_curves.append([[20.0, 30.0]] * 15 + [[20.0, 30.0]])
    add("channel_bad_curves_pump",
        [C_channel("pump", {"mode": "curve", "curve": c})
         for c in bad_curves])

    add("channel_fan_bad_curves",
        [C_channel("fan", {"mode": "curve", "curve": c})
         for c in (bad_curves[:8] + [bad_curves[12], bad_curves[13],
                                     bad_curves[14], bad_curves[15],
                                     bad_curves[16], bad_curves[17]])])

    add("channel_pump_send_error",
        [C_channel("pump", {"mode": "manual", "pct": 50})],
        devices=[D5(send_script=[{"err": "fake channel send"}]), LEAK()])
    add("channel_pump_readback_mismatch",
        [C_channel("pump", {"mode": "manual", "pct": 50}), C_info()],
        devices=[D5(send_script=["drop"]), LEAK()])
    add("channel_with_existing_backup",
        [C_channel("pump", {"mode": "manual", "pct": 50})],
        files={"aqua_backup/d5next_original.bin": b"\xaa\xbb".hex()})
    add("channel_pump_read_all_corrupt",
        [C_channel("pump", {"mode": "manual", "pct": 50})],
        devices=[D5(get_script=["corrupt"] * 5), LEAK()])
    add("channel_d5_gone_midway",
        [C_channel("pump", {"mode": "manual", "pct": 50}),
         C_channel("fan", {"mode": "manual", "pct": 50})],
        enum=[{"devices": ["fake-d5"]}, {"devices": []}])
    add("channel_open_busy",
        [C_channel("pump", {"mode": "manual", "pct": 50})],
        devices=[D5(open_script=[{"err": "busy", "msg": "bận"}]),
                 LEAK()])
    add("channel_pump_and_fan_manual",
        [C_channel("pump", {"mode": "manual", "pct": 55}),
         C_channel("fan", {"mode": "manual", "pct": 45})])


# ---------------------------------------------------------------- case: rgb --
def build_rgb_cases():
    add("rgb_d5_ring_single_blue",
        [C_rgb("d5", "ring", _rgb("single", colors=["#0000ff"]))])
    add("rgb_d5_header_rainbow",
        [C_rgb("d5", "header", _rgb("rainbow"))])
    add("rgb_d5_ring_breathing_red",
        [C_rgb("d5", "ring", _rgb("breathing", colors=["#ff0000"]))])
    add("rgb_d5_ring_blinking",
        [C_rgb("d5", "ring",
               {"effect": "blinking", "colors": ["#000000", "#ff0000"],
                "params": {"speed": 40},
                "flags": {"fade_in": True, "fade_out": False}})])
    add("rgb_d5_ring_colorswitch",
        [C_rgb("d5", "ring",
               {"effect": "colorswitch",
                "colors": ["#00ff00", "#808080", "#ff0000"],
                "params": {"limit1": 25, "limit2": 35},
                "flags": {"fade": True, "blink": False}})])
    add("rgb_d5_ring_swiping",
        [C_rgb("d5", "ring",
               {"effect": "swiping", "colors": ["#ff0000", "#00ff00"],
                "params": {"speed": 35, "smooth": 10, "size": 5,
                           "change_speed": 90, "range": 25},
                "flags": {"reverse": True}})])
    add("rgb_leak_ring_colorsequence",
        [C_rgb("leak", "ring",
               {"effect": "colorsequence",
                "colors": ["#ff0000", "#00ff00", "#0000ff"],
                "params": {"speed": 30, "smooth": 40, "change_speed": 80},
                "flags": {}})])
    add("rgb_leak_ring_single_123456",
        [C_rgb("leak", "ring", _rgb("single", colors=["#123456"]))])
    add("rgb_d5_header_single_white",
        [C_rgb("d5", "header", _rgb("single", colors=["#ffffff"]))])
    add("rgb_d5_ring_colorchange",
        [C_rgb("d5", "ring", _rgb("colorchange",
                                  colors=["#ff0000", "#00ff00"]))])
    add("rgb_d5_ring_laser_and_scanner",
        [C_rgb("d5", "ring", _rgb("scanner")),
         C_rgb("d5", "ring", _rgb("laser"))])

    good_single = _rgb("single")
    cases = [
        ("d5", "ring", {"effect": "bogus", "colors": [], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": ["red"], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": ["#12345"], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": ["#1234567"], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": [123], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": [], "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": ["#ffffff", "#000000"],
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "rainbow", "colors": ["#ffffff"],
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "scanner", "colors": ["#ffffff", "#000000"],
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "scanner", "colors": ["#ffffff"] * 4,
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "blinking", "colors": ["#000000"],
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "blinking", "colors": ["#000000"] * 7,
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "single", "colors": ["#ffffff"],
                        "params": {}, "flags": {"reverse": True}}),
        ("d5", "ring", {"effect": "single", "colors": ["#ffffff"],
                        "params": {"speed": 10}, "flags": {}}),
        ("d5", "ring", {"effect": "breathing", "colors": ["#ffffff"],
                        "params": {"speed": 101}, "flags": {}}),
        ("d5", "ring", {"effect": "breathing", "colors": ["#ffffff"],
                        "params": {"speed": -1}, "flags": {}}),
        ("d5", "ring", {"effect": "breathing", "colors": ["#ffffff"],
                        "params": {"speed": {"$f": "nan"}}, "flags": {}}),
        ("d5", "ring", {"effect": "breathing", "colors": ["#ffffff"],
                        "params": {"speed": True}, "flags": {}}),
        ("d5", "ring", {"effect": "rainbow", "colors": [],
                        "params": {"speed": 10}, "flags": {"reverse": 1}}),
        ("d5", "ring", {"effect": "colorswitch",
                        "colors": ["#00ff00", "#ff0000"],
                        "params": {}, "flags": {}}),
        ("d5", "ring", {"effect": "colorswitch",
                        "colors": ["#00ff00", "#ff0000", "#0000ff"],
                        "params": {"limit1": 25}, "flags": {}}),
        ("d5", "ring", {"effect": "colorswitch",
                        "colors": ["#00ff00", "#ff0000", "#0000ff"],
                        "params": {"limit1": 35, "limit2": 25}, "flags": {}}),
        ("d5", "ring", {"effect": "colorswitch",
                        "colors": ["#00ff00", "#ff0000"],
                        "params": {"limit1": 61}, "flags": {}}),
        ("d5", "ring", {"effect": "colorswitch",
                        "colors": ["#00ff00", "#ff0000"],
                        "params": {"limit1": 9}, "flags": {}}),
        ("leak", "ring", {"effect": "colorswitch",
                          "colors": ["#00ff00", "#ff0000"],
                          "params": {"limit1": 25}, "flags": {}}),
        ("leak", "header", good_single),
        ("d5", "header2", good_single),
        ("d5", "ring", "single"),
        ("d5", "ring", None),
        ("bogus", "ring", good_single),
        ("d5", "", good_single),
        ("d5", None, good_single),
        (None, "ring", good_single),
        ([], "ring", good_single),
    ]
    add("rgb_invalid_1",
        [C_rgb(d, z, rgb) for d, z, rgb in cases[:17]])
    add("rgb_invalid_2",
        [C_rgb(d, z, rgb) for d, z, rgb in cases[17:]])

    add("rgb_d5_with_existing_backup",
        [C_rgb("d5", "ring", _rgb("single", colors=["#abcdef"]))],
        files={"aqua_backup/d5next_original.bin": b"\x01\x02".hex()})
    add("rgb_d5_read_all_corrupt",
        [C_rgb("d5", "ring", _rgb("single", colors=["#abcdef"]))],
        devices=[D5(get_script=["corrupt"] * 5), LEAK()])
    add("rgb_d5_send_error",
        [C_rgb("d5", "ring", _rgb("single", colors=["#abcdef"]))],
        devices=[D5(send_script=[{"err": "fake rgb send"}]), LEAK()])
    add("rgb_d5_readback_mismatch",
        [C_rgb("d5", "ring", _rgb("single", colors=["#abcdef"])), C_info()],
        devices=[D5(send_script=["drop"]), LEAK()])
    add("rgb_leak_write_error",
        [C_rgb("leak", "ring", _rgb("single", colors=["#abcdef"]))],
        devices=[D5(), LEAK(write_script=[{"err": "fake rgb write"}])])
    add("rgb_leak_readback_mismatch",
        [C_rgb("leak", "ring", _rgb("single", colors=["#abcdef"]))],
        devices=[D5(), LEAK(drop_write=True)])


# ---------------------------------------------------------------- case: restore --
def build_restore_cases():
    add("restore_missing_both",
        [C_restore("d5"), C_restore("leak")])
    add("restore_invalid_device",
        [C_restore("bogus"), C_restore(None), C_restore([]), C_restore(3)])

    add("restore_bad_length_d5",
        [C_restore("d5")],
        files={"aqua_backup/d5next_original.bin":
               (b"\x03" + b"\x00" * 10).hex()})
    bad_id = bytearray(make_leak_report())
    bad_id[0] = 0x02
    add("restore_bad_report_id_leak",
        [C_restore("leak")],
        files={"aqua_backup/leakshield_original.bin": bytes(bad_id).hex()})
    bad_crc = bytearray(make_d5_report())
    bad_crc[-1] ^= 0xFF
    add("restore_bad_crc_d5",
        [C_restore("d5")],
        files={"aqua_backup/d5next_original.bin": bytes(bad_crc).hex()})
    add("restore_backup_path_is_dir",
        [C_restore("d5")],
        files={"aqua_backup": "00"})

    orig = make_d5_report()
    backup = bytearray(orig)
    backup[237] = 50
    _put(backup, A.CH_BASE["pump"] + 1, 5000)
    A.set_report_crc(backup)
    add("restore_d5_ok",
        [C_restore("d5")],
        devices=[D5(report=orig), LEAK()],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})
    add("restore_d5_no_change",
        [C_restore("d5")],
        devices=[D5(report=backup), LEAK()],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})

    lbackup = make_leak_report()
    lcur = bytearray(lbackup)
    lcur[10] = 0x77
    lcur[300] ^= 0x5A
    lcur[571] = 10
    lcur[573] = 0x03
    A.set_report_crc(lcur)
    add("restore_leak_keeps_settings_outside",
        [C_restore("leak")],
        devices=[D5(), LEAK(report=lcur)],
        files={"aqua_backup/leakshield_original.bin": bytes(lbackup).hex()})

    add("restore_d5_read_all_corrupt",
        [C_restore("d5")],
        devices=[D5(get_script=["corrupt"] * 5)],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})
    add("restore_d5_send_error",
        [C_restore("d5")],
        devices=[D5(send_script=[{"err": "fake restore send"}])],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})
    add("restore_d5_after_write_keeps_backup",
        [C_light("d5", {"brightness": 30}), C_restore("d5")])
    add("restore_d5_gone_midway",
        [C_restore("d5")],
        enum=[{"devices": []}],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})
    add("restore_d5_open_busy",
        [C_restore("d5")],
        devices=[D5(open_script=[{"err": "busy", "msg": "bận"}]),
                 LEAK()],
        files={"aqua_backup/d5next_original.bin": bytes(backup).hex()})


# ---------------------------------------------------------------- input report --
DECODE_CASES = []


def add_decode(name, kind, data):
    DECODE_CASES.append({"name": name, "fn": kind, "data": bytes(data)})


def build_decode_cases():
    d5 = make_input_d5()
    add_decode("d5_full", "aqua.d5_decode", d5)
    add_decode("d5_valid_full", "aqua.d5_valid", d5)
    add_decode("d5_valid_wrong_id", "aqua.d5_valid", b"\x02" + d5[1:])
    add_decode("d5_valid_short", "aqua.d5_valid", d5[:161])
    add_decode("d5_valid_empty", "aqua.d5_valid", b"")
    add_decode("d5_valid_long", "aqua.d5_valid", d5 + b"\x00" * 10)
    add_decode("d5_empty_id0", "aqua.d5_decode", bytes(162))
    buf = bytearray(162)
    buf[0] = 1
    add_decode("d5_minimal", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    buf[0] = 2
    add_decode("d5_wrong_id", "aqua.d5_decode", buf)
    add_decode("d5_short_161", "aqua.d5_decode", d5[:161])
    add_decode("d5_empty", "aqua.d5_decode", b"")
    buf = bytearray(d5)
    _put(buf, 0x59, 125)
    add_decode("d5_flow_12_5", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    _put(buf, 0x59, 0x7FFF)
    add_decode("d5_flow_no_data", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    _put(buf, 0x59, 1)
    add_decode("d5_flow_0_1", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    _put(buf, 0x57, 0x7FFF)
    _put(buf, 0x37, 0)
    _put(buf, 0x39, 0xFFFF)
    _put(buf, 0x0D, 0x7FFF)
    add_decode("d5_no_data_fields", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    struct.pack_into(">I", buf, 0x18, 0xFFFFFFFF)
    add_decode("d5_power_cycles_max", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    base = 0x6C
    _put(buf, base + 0, 0x7FFF)
    _put(buf, base + 2, 0x7FFF)
    _put(buf, base + 4, 0x7FFF)
    _put(buf, base + 6, 0x7FFF)
    _put(buf, base + 8, 0x7FFF)
    add_decode("d5_pump_all_no_data", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    base = 0x5F
    _put(buf, base + 0, 0x7FFF)
    _put(buf, base + 2, 0x7FFF)
    _put(buf, base + 4, 0x7FFF)
    _put(buf, base + 6, 0x7FFF)
    _put(buf, base + 8, 0x7FFF)
    add_decode("d5_fan_all_no_data", "aqua.d5_decode", buf)
    buf = bytearray(d5)
    _put(buf, 0x6C, 10000)
    _put(buf, 0x6D, 0x7FFE)
    add_decode("d5_pump_pct_100", "aqua.d5_decode", buf)
    add_decode("d5_long", "aqua.d5_decode", d5 + bytes(10))

    leak = make_input_leak()
    add_decode("leak_full", "aqua.leak_decode", leak)
    add_decode("leak_511_prepend", "aqua.leak_decode", leak[1:])
    add_decode("leak_512_zero_id0", "aqua.leak_decode", bytearray(512))
    add_decode("leak_empty", "aqua.leak_decode", b"")
    add_decode("leak_314_too_short", "aqua.leak_decode", leak[:314])
    add_decode("leak_315_min", "aqua.leak_decode", leak[:315])
    add_decode("leak_420", "aqua.leak_decode", leak[:420])
    buf = bytearray(512)
    buf[0] = 1
    buf[265:267] = struct.pack(">H", 0x7FFF)
    buf[285:287] = struct.pack(">H", 0x7FFF)
    buf[287:289] = struct.pack(">H", 0)
    buf[291:293] = struct.pack(">H", 0x7FFF)
    buf[293:295] = struct.pack(">H", 0)
    buf[295:297] = struct.pack(">H", 0x7FFF)
    buf[101:103] = struct.pack(">H", 0x7FFF)
    buf[111:113] = struct.pack(">H", 0x7FFF)
    buf[311:313] = struct.pack(">H", 0)
    buf[313:315] = struct.pack(">H", 0x7FFF)
    add_decode("leak_no_data_mix", "aqua.leak_decode", buf)
    buf = bytearray(512)
    buf[0] = 1
    buf[285:287] = struct.pack(">h", -123)
    buf[265:267] = struct.pack(">H", 12345)
    buf[287:289] = struct.pack(">H", 4567)
    buf[101:103] = struct.pack(">H", 2345)
    buf[111:113] = struct.pack(">H", 6789)
    buf[311:313] = struct.pack(">H", 1234)
    buf[313:315] = struct.pack(">H", 2345)
    add_decode("leak_values", "aqua.leak_decode", buf)
    buf = bytearray(512)
    buf[0] = 1
    buf[285:287] = struct.pack(">h", -32768)
    buf[265:267] = struct.pack(">H", 0)
    buf[287:289] = struct.pack(">h", -1)
    add_decode("leak_negative_pressure", "aqua.leak_decode", buf)
    add_decode("leak_513_long", "aqua.leak_decode", leak + b"\x00")
    add_decode("leak_1_byte", "aqua.leak_decode", b"\x01")
    add_decode("leak_whole_d5_as_leak", "aqua.leak_decode", d5)


def build_all():
    build_info_cases()
    build_light_cases()
    build_channel_cases()
    build_rgb_cases()
    build_restore_cases()
    build_decode_cases()


# ---------------------------------------------------------------- ca ngau nhien --
RND_GET_ERRORS = [
    {"err": "fake đọc lỗi"},
    {"err": "thiết bị bận", "kind": "busy"},
    {"err": "Hết thời gian chờ thiết bị", "kind": "timeout"},
    {"err": "thiết bị mất", "kind": "gone"},
    {"err": "không tìm thấy thiết bị", "kind": "not_found"},
]

LIGHT_VALS = [
    0, 1, 10, 25, 33, 50, 60, 99, 100, 100.0, 0.0, -1, 101, 100.4,
    "50", {"$f": "nan"}, {"$f": "inf"}, {"$f": "-inf"}, True, False,
    None, [], {},
]

PCT_VALS = [
    0, 19.9, 20, 20.0, 35, 50, 55.5, 70, 85, 85.0, 99.99, 100, 100.0,
    -1, 101, {"$f": "nan"}, {"$f": "inf"}, {"$f": "-inf"}, "50", " 50 ",
    "1_0", True, False, None, [], {},
]


def rnd_bytes(rng, n):
    return bytes(rng.randrange(256) for _ in range(n))


def rnd_color(rng):
    return "#%06x" % rng.randrange(1 << 24)


def rnd_report(dev, rng, style=None):
    n = A.CFG_LEN[dev]
    if style is None:
        style = rng.choice(["valid"] * 6 + ["bad_crc"] * 2 +
                           ["wrong_size", "wrong_id"])
    if style == "wrong_size":
        m = rng.choice([0, 1, 2, 3, 16, max(1, n // 2), n - 1, n + 1, n + 8])
        raw = bytearray(rnd_bytes(rng, m))
        if m:
            raw[0] = A.CFG_REPORT_ID
        if m >= 3:
            A.set_report_crc(raw)
        return bytes(raw)
    buf = bytearray(rnd_bytes(rng, n))
    buf[0] = A.CFG_REPORT_ID
    A.set_report_crc(buf)
    if style == "bad_crc":
        i = rng.randrange(1, n)
        buf[i] ^= 1 << rng.randrange(8)
    elif style == "wrong_id":
        buf[0] = rng.choice([0, 1, 2, 4, 5, 0xFF])
    return bytes(buf)


def rnd_get_script(rng, dev):
    out = []
    for _ in range(rng.randrange(0, 5)):
        r = rng.randrange(100)
        if r < 45:
            out.append("ok")
        elif r < 58:
            out.append("corrupt")
        elif r < 66:
            out.append("empty")
        elif r < 78:
            raw = rnd_report(dev, rng,
                             rng.choice(["valid", "wrong_size", "wrong_id"]))
            out.append({"b": raw.hex()})
        else:
            out.append(dict(rng.choice(RND_GET_ERRORS)))
    return out


def rnd_send_script(rng):
    out = []
    for _ in range(rng.randrange(0, 4)):
        r = rng.randrange(100)
        if r < 55:
            out.append("ok")
        elif r < 70:
            out.append("drop")
        else:
            out.append(dict(rng.choice(RND_GET_ERRORS)))
    return out


def rnd_write_script(rng):
    out = []
    for _ in range(rng.randrange(0, 3)):
        r = rng.randrange(100)
        if r < 60:
            out.append("ok")
        elif r < 75:
            out.append("drop")
        else:
            out.append(dict(rng.choice(RND_GET_ERRORS)))
    return out


def rnd_open_script(rng):
    if rng.randrange(100) < 12:
        return [{"err": rng.choice(["busy", "gone", "other"]),
                 "msg": "không mở được thiết bị giả"}]
    return []


def rnd_light_patch(rng):
    if rng.randrange(100) < 4:
        return rng.choice([None, "x", 5, []])
    patch = {}
    if rng.randrange(100) < 70:
        patch["brightness"] = rng.choice(LIGHT_VALS)
    if rng.randrange(100) < 60:
        patch["on"] = rng.choice([True, False, True, False, 1, "true", None])
    if rng.randrange(100) < 10:
        patch["extra"] = rng.choice([1, None, True])
    return patch


def rnd_valid_curve(rng, channel):
    t0 = rng.randrange(10, 25)
    t1 = rng.randrange(45, 61)
    tstep = (t1 - t0) / 15.0
    temps = [round(t0 + i * tstep, 2) for i in range(16)]
    if channel == "pump":
        p0 = rng.randrange(20, 61)
        p1 = rng.randrange(max(60, p0), 101)
    else:
        p0 = rng.randrange(0, 50)
        p1 = rng.randrange(max(p0, 50), 101)
    pstep = (p1 - p0) / 15.0
    pcts = [round(p0 + i * pstep, 2) for i in range(16)]
    return [[t, p] for t, p in zip(temps, pcts)]


def rnd_bad_curve(rng, channel):
    c = rnd_valid_curve(rng, channel)
    r = rng.randrange(100)
    if r < 20:
        return c[:rng.randrange(0, 16)]
    if r < 35:
        return c + [c[-1]]
    if r < 55:
        c[rng.randrange(16)][1] = -rng.randrange(1, 50)
    elif r < 70:
        c[rng.randrange(16)][0] = rng.choice([9.0, 60.5, 100.0])
    elif r < 85:
        c[rng.randrange(16)][1] = rng.choice([101.0, 150.0])
    else:
        c[rng.randrange(16)] = rng.choice(
            ["x", [1], {"a": 1}, [20.0, True]])
    return c


def rnd_channel_call(rng):
    if rng.randrange(100) < 15:
        return C_channel(rng.choice(["pump", "fan", "bogus", "", None, 1, []]),
                         rng.choice([None, [], "x", 5, {}]))
    channel = rng.choice(["pump", "fan"])
    mode = rng.choice(["manual"] * 5 + ["curve"] * 3 +
                      ["pid", "other", None, 1])
    patch = {"mode": mode}
    if mode == "manual":
        patch["pct"] = rng.choice(PCT_VALS)
    elif mode == "curve":
        if rng.randrange(100) < 40:
            patch["curve"] = rnd_valid_curve(rng, channel)
        else:
            patch["curve"] = rnd_bad_curve(rng, channel)
    elif rng.randrange(100) < 50:
        patch["pct"] = rng.choice(PCT_VALS)
    if rng.randrange(100) < 15:
        patch["extra"] = rng.choice([1, "x", None])
    return C_channel(channel, patch)


def rnd_rgb_call(rng):
    if rng.randrange(100) < 8:
        return C_rgb(rng.choice(["d5", "leak", "bogus", None, [], 3]),
                     rng.choice(["ring", "header", "x"]),
                     rng.choice([None, "single", 5, []]))
    eid = rng.choice(list(A._ORDER))
    spec = A._EFFECTS[eid]
    if rng.randrange(100) < 75:
        colors = []
        for _ in range(rng.randrange(0, 8)):
            if rng.randrange(100) < 85:
                colors.append(rnd_color(rng))
            else:
                colors.append(rng.choice(
                    ["red", "#12345", "#1234567", 123, None, ""]))
    else:
        colors = rng.choice([None, "x", 5, {}])
    params = {}
    for p in spec["params"]:
        if rng.randrange(100) < 70:
            if rng.randrange(100) < 80:
                params[p["key"]] = rng.randrange(p["min"] - 5, p["max"] + 6)
            else:
                params[p["key"]] = rng.choice(
                    [{"$f": "nan"}, {"$f": "inf"}, "x", True, None, -1, 1000])
    if rng.randrange(100) < 10:
        params["bogus"] = rng.randrange(100)
    flags = {}
    for f in spec["flags"]:
        if rng.randrange(100) < 70:
            flags[f["key"]] = rng.choice(
                [True, False] * 6 + [1, "true", None])
    if rng.randrange(100) < 10:
        flags["bogus"] = rng.choice([True, False])
    rgb = {
        "effect": eid if rng.randrange(100) < 92
        else rng.choice(["bogus", None, 5]),
        "colors": colors,
        "params": params,
        "flags": flags,
    }
    if rng.randrange(100) < 5:
        rgb = rng.choice([None, [], "x", 5])
    return C_rgb(rng.choice(["d5", "d5", "leak"]),
                 rng.choice(["ring", "header", "x", None]), rgb)


def rnd_valid_rgb(device, rng):
    eids = [e for e in A._ORDER if device in A._EFFECTS[e]["devices"]]
    eid = rng.choice(eids)
    spec = A._EFFECTS[eid]
    n = rng.randrange(spec["cmin"], spec["cmax"] + 1)
    colors = [rnd_color(rng) for _ in range(n)]
    params = {}
    if spec["special"] == "colorswitch":
        for i in range(n - 1):
            params[f"limit{i + 1}"] = 10 + i * 9
    else:
        for p in spec["params"]:
            params[p["key"]] = rng.randrange(p["min"], p["max"] + 1)
    flags = {f["key"]: rng.choice([True, False]) for f in spec["flags"]}
    return {"effect": eid, "colors": colors, "params": params, "flags": flags}


def rnd_device(dev, rng, report_style=None):
    style = report_style or rng.choice(
        ["valid", "valid", "valid", "bad_crc", "wrong_size", "wrong_id"])
    rep = rnd_report(dev, rng, style)
    kw = {
        "open_script": rnd_open_script(rng),
        "get_script": rnd_get_script(rng, dev),
        "send_script": rnd_send_script(rng),
        "write_script": rnd_write_script(rng),
        "drop_write": rng.randrange(100) < 10,
    }
    return D5(report=rep, **kw) if dev == "d5" else LEAK(report=rep, **kw)


def build_clean_leak_case(rng, idx):
    devs = [LEAK(report=rnd_report("leak", rng, "valid"))]
    files = {}
    if rng.randrange(100) < 40:
        files["aqua_backup/leakshield_original.bin"] = rnd_report(
            "leak", rng, "valid").hex()
    calls = []
    if rng.randrange(2) == 0:
        patch = {"brightness": rng.randrange(0, 101)}
        if rng.randrange(2):
            patch["on"] = rng.choice([True, False])
        calls.append(C_light("leak", patch))
    else:
        calls.append(C_rgb("leak", "ring", rnd_valid_rgb("leak", rng)))
    if rng.randrange(100) < 70:
        if rng.randrange(2):
            calls.append(C_rgb("leak", "ring", rnd_valid_rgb("leak", rng)))
        else:
            calls.append(C_light("leak",
                                 {"brightness": rng.randrange(0, 101)}))
    if rng.randrange(100) < 40:
        calls.append(C_restore("leak"))
    if rng.randrange(100) < 30:
        calls.append(C_info(refresh=rng.choice([True, False]),
                            live=rng.choice([LIVE0, LIVE1])))
    add(f"rnd_mgr_{idx:02d}", calls, devices=devs, files=files,
        clock=TS, tz=0, random_case=True)


def build_clean_d5_case(rng, idx):
    devs = [D5(report=rnd_report("d5", rng, "valid"))]
    files = {}
    if rng.randrange(100) < 35:
        files["aqua_backup/d5next_original.bin"] = rnd_report(
            "d5", rng, "valid").hex()
    calls = []
    if rng.randrange(2) == 0:
        calls.append(C_light("d5", {"brightness": rng.randrange(0, 101)}))
    else:
        calls.append(C_rgb("d5", rng.choice(["ring", "header"]),
                           rnd_valid_rgb("d5", rng)))
    if rng.randrange(100) < 70:
        if rng.randrange(3) == 0:
            ch = rng.choice(["pump", "fan"])
            calls.append(C_channel(
                ch, {"mode": "manual", "pct": rng.randrange(0, 101)}))
        elif rng.randrange(2) == 0:
            calls.append(C_rgb("d5", "ring", rnd_valid_rgb("d5", rng)))
        else:
            calls.append(C_light("d5", {"brightness": rng.randrange(0, 101)}))
    if rng.randrange(100) < 35:
        calls.append(C_restore("d5"))
    if rng.randrange(100) < 30:
        calls.append(C_info(refresh=rng.choice([True, False]),
                            live=rng.choice([LIVE0, LIVE1])))
    add(f"rnd_mgr_{idx:02d}", calls, devices=devs, files=files,
        clock=TS, tz=0, random_case=True)


def build_chaos_case(rng, idx):
    mode = rng.randrange(3)
    devs = []
    if mode in (0, 2):
        devs.append(rnd_device("d5", rng))
    if mode in (1, 2):
        devs.append(rnd_device("leak", rng))
    enum = []
    if rng.randrange(100) < 8:
        enum.append({"err": rng.choice(["busy", "gone", "other"]),
                     "msg": "lỗi dò thiết bị giả"})
    if rng.randrange(100) < 25:
        # Danh sach rong: khong tra thiet bi nao cho lan do ke tiep.
        # (Khong liet ke cheo path cua thiet bi khac PID vi HID that
        # khong bao gio tra ve thiet bi khac PID duoc hoi.)
        enum.append({"devices": []})
    files = {}
    if rng.randrange(100) < 30:
        dev_b = rng.choice(["d5", "leak"])
        name = A.BACKUP_NAME[dev_b]
        r = rng.randrange(100)
        if r < 40:
            files[f"aqua_backup/{name}"] = rnd_report(
                dev_b, rng,
                rng.choice(["valid", "valid", "bad_crc",
                            "wrong_size", "wrong_id"])).hex()
        elif r < 55:
            files["aqua_backup"] = rng.choice(["00ff", "00", ""])
        else:
            files[f"aqua_backup/{name}"] = rnd_bytes(
                rng, rng.randrange(0, 6)).hex()
    if (rng.randrange(100) < 10 and "aqua_backup" not in files
            and not any(k.startswith("aqua_backup/") for k in files)):
        files["aqua_backup"] = "00ff"
    calls = []
    for _ in range(rng.randrange(1, 4)):
        m = rng.choice(["info", "channel", "light", "rgb", "restore"])
        if m == "info":
            calls.append(C_info(refresh=rng.choice([True, False]),
                                live=rng.choice([LIVE0, LIVE1])))
        elif m == "channel":
            calls.append(rnd_channel_call(rng))
        elif m == "light":
            calls.append(C_light(
                rng.choice(["d5", "leak", "d5", "bogus", None]),
                rnd_light_patch(rng)))
        elif m == "rgb":
            calls.append(rnd_rgb_call(rng))
        else:
            calls.append(C_restore(
                rng.choice(["d5", "leak", "bogus", None])))
    add(f"rnd_mgr_{idx:02d}", calls, devices=devs, files=files,
        enum=enum, clock=TS, tz=0, random_case=True)


def build_random_manager_cases(rng, count=72):
    n_leak = count // 3
    n_d5 = count // 3
    for i in range(count):
        if i < n_leak:
            build_clean_leak_case(rng, i)
        elif i < n_leak + n_d5:
            build_clean_d5_case(rng, i)
        else:
            build_chaos_case(rng, i)


def rnd_decode_data(fn, rng):
    if fn == "aqua.leak_decode" and rng.randrange(100) < 70:
        n = rng.choice([314, 315, 316, 419, 420, 511, 512, 513])
    else:
        n = rng.choice([0, 1, 2, 3, 161, 162, 163, 313, 314, 315, 316,
                        419, 420, 421, 511, 512, 513, 750, 809,
                        rng.randrange(0, 200)])
    data = bytearray(rnd_bytes(rng, n))
    if n:
        data[0] = rng.choice([0, 1, 1, 1, 2, 0xFF])
    if n >= 3:
        for _ in range(rng.randrange(0, 8)):
            off = rng.randrange(0, n - 1)
            struct.pack_into(">H", data, off, rng.choice(
                [0, 0x7FFF, 0x8000, 0xFFFF, rng.randrange(0x10000)]))
    return bytes(data)


def build_random_decode_cases(rng, count=40):
    fns = ["aqua.d5_decode", "aqua.d5_valid", "aqua.leak_decode"]
    for i in range(count):
        fn = fns[i % 3] if i < 6 else rng.choice(fns)
        add_decode(f"rnd_dec_{i:02d}", fn, rnd_decode_data(fn, rng))


def build_random(rng):
    build_random_manager_cases(rng)
    build_random_decode_cases(rng)


# ---------------------------------------------------------------- chay 1 case --
def scan_files(cfg_dir):
    out = {}
    for dirpath, dirnames, filenames in os.walk(cfg_dir):
        dirnames.sort()
        filenames.sort()
        for fn in filenames:
            p = os.path.join(dirpath, fn)
            rel = os.path.relpath(p, cfg_dir).replace(os.sep, "/")
            with open(p, "rb") as fh:
                out[rel] = fh.read().hex()
    return {k: out[k] for k in sorted(out)}


def run_manager_case(scen, base_dir):
    name = scen["name"]
    case_dir = tempfile.mkdtemp(prefix=f"{name}-", dir=base_dir)
    ops = []
    hid = FakeHid(scen, ops)
    fclock = FakeClock(scen.get("clock", TS))
    try:
        for rel, hx in (scen.get("files") or {}).items():
            p = os.path.join(case_dir, *rel.split("/"))
            parent = os.path.dirname(p)
            if parent:
                os.makedirs(parent, exist_ok=True)
            with open(p, "wb") as fh:
                fh.write(bytes.fromhex(hx))
            os.utime(p, (TS, TS))
        mgr = RecMgr(fclock, log=lambda _m: None, hid=hid,
                     sleep=fclock.sleep, clock=fclock.monotonic,
                     config_dir=case_dir)
        results = []
        for call in scen["calls"]:
            m = call["m"]
            sleep_mark = len(fclock.sleeps)
            if m == "info":
                live = pyval(call.get("live")) if "live" in call else None
                out = mgr.info(bool(call.get("refresh", False)), live=live)
            elif m == "set_channel":
                out = mgr.set_channel(pyval(call["channel"]), pyval(call["patch"]))
            elif m == "set_light":
                out = mgr.set_light(pyval(call["device"]), pyval(call["patch"]))
            elif m == "set_rgb":
                out = mgr.set_rgb(pyval(call["device"]), pyval(call["zone"]),
                                  pyval(call["rgb"]))
            elif m == "restore":
                out = mgr.restore(pyval(call["device"]))
            else:
                raise AssertionError(f"lenh la: {m!r}")
            results.append({
                "out": enc(normalize(out, case_dir)),
                "files": {k: v for k, v in scan_files(case_dir).items()},
                "sleeps": enc([fclock.sleeps[i]
                               for i in range(sleep_mark, len(fclock.sleeps))]),
            })
        return {
            "results": results,
            "ops": normalize(enc(ops), case_dir),
        }
    finally:
        import shutil
        shutil.rmtree(case_dir, ignore_errors=True)


def run_decode_case(c):
    d = c["data"]
    kind = c["fn"]
    if kind == "aqua.d5_decode":
        return aqua_d5next.decode_report(d)
    if kind == "aqua.d5_valid":
        return aqua_d5next.valid_report(d)
    if kind == "aqua.leak_decode":
        return aqua_leakshield.decode_report(d)
    raise AssertionError(f"decode la: {kind!r}")


def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    build_all()
    build_random(random.Random(SEED))
    base_dir = os.path.join(ROOT, "rust", "target", "parity-aqua-rec",
                            str(SEED))
    os.makedirs(base_dir, exist_ok=True)
    n_mgr = 0
    n_dec = 0
    with open(args.out, "w", encoding="utf-8") as fh:
        for scen in SCENARIOS:
            out = run_manager_case(scen, base_dir)
            rec = {"fn": "aqua.manager", "args": [enc(scen)], "out": enc(out)}
            fh.write(json.dumps(rec, ensure_ascii=False,
                                separators=(",", ":")) + "\n")
            n_mgr += 1
        for c in DECODE_CASES:
            out = run_decode_case(c)
            rec = {"fn": c["fn"], "args": [{"$b": c["data"].hex()}],
                   "out": enc(out)}
            fh.write(json.dumps(rec, ensure_ascii=False,
                                separators=(",", ":")) + "\n")
            n_dec += 1
    print(f"{n_mgr} manager case + {n_dec} input case, seed={SEED}")


if __name__ == "__main__":
    main()
