#!/usr/bin/env python3
"""Ghi hanh vi Aura mainboard (`aura_mb.py`) cho parity.

Ba loai dong:
  aura.device             - AuraMainboard voi HID gia + dong ho gia
  aura.runner             - MbTempRunner._run() dong bo voi HID gia
  aura.dynamic_lighting   - windows_dynamic_lighting(read) voi registry gia

Cung seed -> cung file JSONL tung byte: TZ=UTC0, khong ngu that, thu tu dict
Python co dinh. Cac ca co dinh chay truoc, sau do them 70 ca sinh tu
`random.Random(seed)` (mau, so LED, kenh, cau hinh tung cong, che do, nhiet do
theo thoi gian, loi/thieu byte o vi tri ngau nhien).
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
from contextlib import contextmanager
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import aura_mb  # noqa: E402

DEFAULT = object()


# ===========================================================================
# enc: JSON an toan, giu bytes / float dac biet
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
# Dong ho gia + time proxy
# ===========================================================================
class FakeClock:
    def __init__(self, start=0.0, step=0.1):
        self.now = float(start)
        self.step = float(step)
        self.sleeps = []

    def monotonic(self):
        return self.now

    def time(self):
        return self.now

    def sleep(self, seconds):
        s = float(seconds)
        self.sleeps.append(s)
        self.now += s

    def advance(self, seconds):
        self.now += float(seconds)


class TimeProxy:
    def __init__(self, clock):
        self._clock = clock

    def monotonic(self):
        return self._clock.monotonic()

    def time(self):
        return self._clock.time()

    def sleep(self, seconds):
        self._clock.sleep(seconds)


@contextmanager
def patched_time(clock):
    old = aura_mb.time
    aura_mb.time = TimeProxy(clock)
    try:
        yield
    finally:
        aura_mb.time = old


# ===========================================================================
# HID gia
# ===========================================================================
class FakeDev:
    def __init__(self, bus):
        self.bus = bus
        self.path = None
        self.opened = False
        self.pending = None

    def open_path(self, path):
        bus = self.bus
        dev = bus.by_path.get(path)
        if dev is None:
            msg = f"không thấy thiết bị HID {path}"
            bus.ops.append({"op": "open", "path": path,
                            "result": {"err": "not_found", "msg": msg}})
            raise OSError(msg)
        count = bus.open_counts.get(path, 0)
        bus.open_counts[path] = count + 1
        err = dev.get("open_error")
        if err is not None and not (dev.get("open_error_once") and count > 0):
            msg = dev.get("open_error_msg") or "không mở được HID"
            bus.ops.append({"op": "open", "path": path,
                            "result": {"err": err, "msg": msg}})
            raise OSError(msg)
        self.path = path
        self.opened = True
        self.pending = None
        bus.ops.append({"op": "open", "path": path, "result": {"ok": True}})

    def close(self):
        if self.opened:
            self.bus.ops.append({"op": "close", "path": self.path})
            self.opened = False
            self.pending = None

    def write(self, buf):
        data = bytes(buf)
        if not self.opened:
            msg = "thiết bị đã đóng"
            self.bus.ops.append({"op": "write", "data": {"$b": data.hex()},
                                 "result": {"err": "closed", "msg": msg}})
            raise OSError(msg)
        dev = self.bus.by_path[self.path]
        entries = dev.get("write_results") or []
        idx = self.bus.write_idx.get(self.path, 0)
        entry = entries[idx] if idx < len(entries) else None
        self.bus.write_idx[self.path] = idx + 1
        if isinstance(entry, dict) and "err" in entry:
            kind = entry["err"]
            msg = entry.get("msg", "lỗi ghi HID")
            self.bus.ops.append({"op": "write", "data": {"$b": data.hex()},
                                 "result": {"err": kind, "msg": msg}})
            raise OSError(msg)
        if isinstance(entry, dict) and "n" in entry:
            n = int(entry["n"])
        else:
            n = 65
        self.bus.ops.append({"op": "write", "data": {"$b": data.hex()},
                             "result": {"ok": n}})
        if len(data) >= 2 and data[1] == 0x82 and dev.get("fw_reply") is not None:
            self.pending = bytes.fromhex(dev["fw_reply"])
        elif len(data) >= 2 and data[1] == 0xB0 and dev.get("table_reply") is not None:
            self.pending = bytes.fromhex(dev["table_reply"])
        return n

    def read(self, size, timeout):
        if self.pending is not None:
            data = self.pending
            self.pending = None
        else:
            self.bus.clock.advance(self.bus.clock_step)
            data = b""
        self.bus.ops.append({"op": "read", "size": size, "timeout": timeout,
                             "result": {"bytes": {"$b": data.hex()}}})
        return data


class FakeHidModule:
    def __init__(self, devices, clock, clock_step, ops):
        self.devices = devices
        self.clock = clock
        self.clock_step = clock_step
        self.ops = ops
        self.by_path = {d["path"]: d for d in devices}
        self.open_counts = {}
        self.write_idx = {}

    def enumerate(self, vid, pid):
        out = []
        for d in self.devices:
            out.append({
                "path": d["path"],
                "product_id": d["pid"],
                "usage_page": d["usage_page"],
                "usage": d["usage"],
                "interface_number": d["interface_number"],
                "product_string": d["product"],
            })
        return out

    def device(self):
        return FakeDev(self)


# ===========================================================================
# Helper dung HID / phan hoi
# ===========================================================================
def make_table(n_argb=5, mb_leds=1):
    t = bytearray(60)
    if len(t) > 0x02:
        t[0x02] = int(n_argb) & 0xFF
    if len(t) > 0x1B:
        t[0x1B] = int(mb_leds) & 0xFF
    return bytes(t)


def make_fw_reply(fw="AULA3-AR36-0106", report_id=True, pad=65):
    payload = fw if isinstance(fw, (bytes, bytearray)) else str(fw).encode("ascii")
    b = bytearray(([0xEC] if report_id else []) + [0x02]) + payload
    if pad is not None and len(b) < pad:
        b += bytes(pad - len(b))
    return bytes(b).hex()


def make_table_reply(n_argb=5, mb_leds=1, report_id=True):
    b = bytearray(([0xEC] if report_id else []) + [0x30, 0x00, 0x00])
    b += make_table(n_argb, mb_leds)
    return bytes(b).hex()


def mk_device(path="hidraw0", pid=0x1BED, usage_page=0xFF72, usage=0x00A1,
              interface_number=0, product="AURA LED Controller", serial="",
              open_error=None, open_error_msg=None, open_error_once=False,
              fw="AULA3-AR36-0106", n_argb=5, mb_leds=1,
              fw_reply=DEFAULT, table_reply=DEFAULT, write_results=None):
    if fw_reply is DEFAULT:
        fw_reply = make_fw_reply(fw)
    if table_reply is DEFAULT:
        table_reply = make_table_reply(n_argb, mb_leds)
    d = {
        "path": path,
        "pid": int(pid),
        "usage_page": int(usage_page),
        "usage": int(usage),
        "interface_number": int(interface_number),
        "product": product,
        "serial": serial,
        "open_error": open_error,
        "fw_reply": fw_reply,
        "table_reply": table_reply,
        "write_results": copy.deepcopy(list(write_results or [])),
    }
    if open_error is not None:
        d["open_error_msg"] = (
            open_error_msg if open_error_msg is not None else "không mở được HID"
        )
    if open_error_once:
        d["open_error_once"] = True
    return d


def make_cfg(sync=False, sel="g1", all_upd=None, port_upd=None, temp_upd=None,
             effect_base=DEFAULT):
    m = aura_mb.default_cfg()
    m["sync"] = bool(sync)
    m["sel"] = sel
    if all_upd:
        m["all"].update(all_upd)
    if temp_upd:
        m["temp"].update(temp_upd)
    if port_upd:
        for pid, up in port_upd.items():
            m["ports"][pid].update(up)
    if effect_base is not DEFAULT:
        m["effect_base"] = effect_base
    return m


def all_ports_upd(**upd):
    return {p["id"]: dict(upd) for p in aura_mb.PORTS}


def aura_state(a):
    return {
        "is_open": bool(a.is_open),
        "fw": a.fw,
        "pid": a.pid,
        "n_argb": int(a.n_argb),
        "mb_leds": int(a.mb_leds),
        "table_hex": a.table_hex(),
        "effect_base": a.effect_base,
        "pause_temp": bool(a.pause_temp),
    }


# ===========================================================================
# Kich ban aura.device
# ===========================================================================
DEVICE_SCENARIOS = []


def add_device(name, devices, calls, clock_start=0.0, clock_step_on_empty_read=0.1):
    DEVICE_SCENARIOS.append({
        "name": name,
        "devices": devices,
        "clock_start": float(clock_start),
        "clock_step_on_empty_read": float(clock_step_on_empty_read),
        "calls": calls,
    })


def build_device_cases():
    # ---------------- candidates ----------------
    add_device("cand_empty_open_error", [], [
        {"m": "candidates"}, {"m": "open"}, {"m": "is_open"},
    ])
    add_device("cand_known_usage", [
        mk_device(path="p-known-usage", pid=0x1BED, usage_page=0xFF72),
    ], [{"m": "candidates"}])
    add_device("cand_known_wrong_usage", [
        mk_device(path="p-known-wrong", pid=0x1AA6, usage_page=0x0001),
    ], [{"m": "candidates"}])
    add_device("cand_usage_only_unknown", [
        mk_device(path="p-usage-unknown", pid=0x1234, usage_page=0xFF72),
    ], [{"m": "candidates"}])
    add_device("cand_lcd_usage_match", [
        mk_device(path="p-lcd", pid=0x1D93, usage_page=0xFF72),
    ], [{"m": "candidates"}])
    add_device("cand_lcd_wrong_usage", [
        mk_device(path="p-lcd-wrong", pid=0x1C83, usage_page=0x0002),
    ], [{"m": "candidates"}])
    add_device("cand_dup_paths", [
        mk_device(path="p-dup", pid=0x1BED, usage_page=0xFF72),
        mk_device(path="p-dup", pid=0x1BED, usage_page=0xFF72),
        mk_device(path="p-other", pid=0x1AA6, usage_page=0x0001),
    ], [{"m": "candidates"}])
    add_device("cand_order_four_passes", [
        mk_device(path="p-lcd", pid=0x1D93, usage_page=0xFF72),
        mk_device(path="p-known-wrong", pid=0x1AA6, usage_page=0x0001),
        mk_device(path="p-usage-unknown", pid=0x1234, usage_page=0xFF72),
        mk_device(path="p-known-usage", pid=0x19AF, usage_page=0xFF72),
        mk_device(path="p-known-wrong2", pid=0x1867, usage_page=0x0002),
        mk_device(path="p-usage-known", pid=0x1BED, usage_page=0xFF72),
    ], [{"m": "candidates"}])
    add_device("cand_lcd_and_known_open", [
        mk_device(path="p-lcd", pid=0x1D93, usage_page=0xFF72, fw="AUMA0-E6K5"),
        mk_device(path="p-known", pid=0x1BED, usage_page=0xFF72),
    ], [{"m": "candidates"}, {"m": "open"}, {"m": "info"}])
    add_device("cand_lcd_wrong_usage_open_error", [
        mk_device(path="p-lcd-wrong", pid=0x1C83, usage_page=0x0002),
    ], [{"m": "candidates"}, {"m": "open"}])

    # ---------------- open thanh cong ----------------
    add_device("open_ok_aula3_info", [mk_device()], [
        {"m": "open"}, {"m": "is_open"}, {"m": "info"},
    ])
    add_device("open_ok_auma0_info", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_aula3_mb0", [
        mk_device(fw="AULA3-AR36-0106", n_argb=0, mb_leds=0),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_fw_no_report_id", [
        mk_device(fw_reply=make_fw_reply("AULA3-AR36-0106", report_id=False)),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_table_no_report_id", [
        mk_device(table_reply=make_table_reply(4, 2, report_id=False)),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_table_short_empty", [
        mk_device(table_reply=bytes([0xEC, 0x30, 0, 0]).hex()),
    ], [{"m": "open"}, {"m": "info"}, {"m": "effect_channel", "ch": 0}])
    add_device("open_ok_table_zero_counts", [
        mk_device(n_argb=0, mb_leds=0),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_table_n2_m6", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_table_n6_m60", [
        mk_device(n_argb=6, mb_leds=60),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_fw_nul", [
        mk_device(fw_reply=make_fw_reply(b"AUMA0-E6K5\x00junk")),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_fw_high_bytes", [
        mk_device(fw_reply=make_fw_reply(b"AUMA0-\xff\x80")),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_fw_16_ascii_no_nul", [
        mk_device(fw_reply=make_fw_reply(b"AULA3-AR36-0106X")),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_fw_short_bad", [
        mk_device(fw_reply=make_fw_reply(b"A")),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_fw_empty_payload", [
        mk_device(fw_reply=make_fw_reply(b"")),
    ], [{"m": "open"}, {"m": "is_open"}])
    add_device("open_fw_bad_prefix", [
        mk_device(fw_reply=make_fw_reply("XXXX0-E6K5")),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_fw_reply_null", [
        mk_device(fw_reply=None),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_table_reply_null", [
        mk_device(table_reply=None),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_reopen_after_close", [mk_device()], [
        {"m": "open"}, {"m": "info"}, {"m": "close"}, {"m": "is_open"},
        {"m": "open"}, {"m": "info"},
    ])
    add_device("open_twice_noop", [mk_device()], [
        {"m": "open"}, {"m": "open"}, {"m": "info"},
    ])
    add_device("open_only_lcd_usage_open", [
        mk_device(path="p-lcd", pid=0x1D93, usage_page=0xFF72, fw="AUMA0-E6K5"),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_short_writes_n10", [
        mk_device(write_results=[{"n": 10}, {"n": 10}]),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_ok_write_results_ok_string", [
        mk_device(write_results=["ok", "ok"]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F, 0x55]},
        {"m": "is_open"}])
    add_device("open_clock_start_nonzero", [
        mk_device(),
    ], [{"m": "open"}, {"m": "info"}], clock_start=12.5)

    for kind in ("not_found", "busy", "gone", "other", "timeout"):
        kw = {}
        if kind == "busy":
            kw["open_error_msg"] = "fake open busy"
        add_device(f"open_error_{kind}", [
            mk_device(open_error=kind, **kw),
        ], [{"m": "open"}, {"m": "is_open"}])
    add_device("open_first_fail_then_ok", [
        mk_device(path="p-a", open_error="busy", open_error_msg="fake busy"),
        mk_device(path="p-b"),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_all_fail_two", [
        mk_device(path="p-a", open_error="busy", open_error_msg="fake busy"),
        mk_device(path="p-b", open_error="gone", open_error_msg="fake gone"),
    ], [{"m": "open"}])
    add_device("open_fw_null_first_then_second_ok", [
        mk_device(path="p-a", fw_reply=None),
        mk_device(path="p-b"),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_table_null_first_then_second_ok", [
        mk_device(path="p-a", table_reply=None),
        mk_device(path="p-b"),
    ], [{"m": "open"}, {"m": "info"}])
    add_device("open_error_once_retry_call", [
        mk_device(path="p-once", open_error="busy",
                  open_error_msg="fake open once", open_error_once=True),
    ], [{"m": "open"}, {"m": "is_open"}, {"m": "open"}, {"m": "info"}])
    add_device("close_without_open", [mk_device()], [
        {"m": "close"}, {"m": "is_open"},
    ])
    add_device("close_twice", [mk_device()], [
        {"m": "open"}, {"m": "close"}, {"m": "close"}, {"m": "is_open"},
    ])

    # ---------------- _write ----------------
    add_device("write_not_open", [mk_device()], [
        {"m": "write", "body": [0x35]},
    ])
    add_device("write_empty_body_open", [mk_device()], [
        {"m": "open"}, {"m": "write", "body": []},
    ])
    add_device("write_short_body_pad", [mk_device()], [
        {"m": "open"}, {"m": "write", "body": [0x35, 0x02, 0, 0, 0x01]},
    ])
    add_device("write_long_body_truncates", [mk_device()], [
        {"m": "open"}, {"m": "write", "body": list(range(100))},
    ])
    add_device("write_result_n10", [
        mk_device(write_results=[None, None, {"n": 10}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F, 0x55]}, {"m": "is_open"}])
    add_device("write_err_other", [
        mk_device(write_results=[None, None,
                                 {"err": "other", "msg": "fake write other"}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F, 0x55]}, {"m": "is_open"}])
    add_device("write_err_busy_then_next_ok", [
        mk_device(write_results=[None, None,
                                 {"err": "busy", "msg": "fake write busy"}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F, 0x55]},
        {"m": "write", "body": [0x3F, 0x55]}, {"m": "is_open"}])
    add_device("write_err_gone", [
        mk_device(write_results=[None, None,
                                 {"err": "gone", "msg": "fake write gone"}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F]}, {"m": "is_open"}])
    add_device("write_err_timeout", [
        mk_device(write_results=[None, None,
                                 {"err": "timeout", "msg": "fake write timeout"}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F]}, {"m": "is_open"}])
    add_device("write_negative_n_closes", [
        mk_device(write_results=[None, None, {"n": -1}]),
    ], [{"m": "open"}, {"m": "write", "body": [0x3F]}, {"m": "is_open"},
        {"m": "info"}])
    add_device("write_after_close", [mk_device()], [
        {"m": "open"}, {"m": "close"}, {"m": "write", "body": [0x3F]},
        {"m": "is_open"},
    ])

    # ---------------- _ask ----------------
    add_device("ask_ok_fw_reply", [mk_device()], [
        {"m": "open"}, {"m": "ask", "cmd": 0x82, "reply": 0x02, "timeout": 5},
    ])
    add_device("ask_ok_table_reply", [mk_device()], [
        {"m": "open"}, {"m": "ask", "cmd": 0xB0, "reply": 0x30, "timeout": 5},
    ])
    add_device("ask_reply_no_ec", [
        mk_device(fw_reply=make_fw_reply("AULA3-AR36-0106", report_id=False)),
    ], [{"m": "open"}, {"m": "ask", "cmd": 0x82, "reply": 0x02, "timeout": 5}])
    add_device("ask_mismatch_then_timeout", [mk_device()], [
        {"m": "open"}, {"m": "ask", "cmd": 0x82, "reply": 0x99, "timeout": 2},
    ])
    add_device("ask_timeout_zero", [mk_device()], [
        {"m": "open"}, {"m": "ask", "cmd": 0x82, "reply": 0x02, "timeout": 0},
    ])
    add_device("ask_closed_error", [mk_device()], [
        {"m": "ask", "cmd": 0x82, "reply": 0x02, "timeout": 5},
    ])

    # ---------------- set_effect / commit / direct / colors ----------------
    mode_codes = [0x01, 0x02, 0x03, 0x04, 0x05, 0x0B, 0x09, 0x07, 0x0D,
                  0x00, 0xFF]
    calls = [{"m": "open"}]
    for i, code in enumerate(mode_codes):
        calls.append({"m": "set_effect", "ch": i % 4, "mode": code,
                      "rgb": [(i * 37 + 10) % 256, (i * 53) % 256, (i * 71 + 3) % 256]})
    calls += [{"m": "commit"}, {"m": "info"}]
    add_device("set_effect_modes_aula3", [mk_device()], calls)
    add_device("set_effect_modes_auma0", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=1),
    ], copy.deepcopy(calls))

    add_device("set_effect_aula3_channels", [mk_device()], [
        {"m": "open"},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [255, 0, 0]},
        {"m": "set_effect", "ch": 1, "mode": 0x02, "rgb": [0, 255, 0]},
        {"m": "set_effect", "ch": 2, "mode": 0x01, "rgb": [0, 0, 255]},
        {"m": "set_effect", "ch": 3, "mode": 0x01, "rgb": [255, 255, 0]},
        {"m": "set_effect", "ch": 4, "mode": 0x01, "rgb": [0, 255, 255]},
        {"m": "set_effect", "ch": 5, "mode": 0x01, "rgb": [255, 0, 255]},
        {"m": "set_effect", "ch": 19, "mode": 0x01, "rgb": [1, 2, 3]},
        {"m": "set_effect", "ch": 20, "mode": 0x01, "rgb": [4, 5, 6]},
    ])
    add_device("set_effect_effect_base_2", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=2)},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [255, 0, 0]},
        {"m": "set_effect", "ch": 1, "mode": 0x02, "rgb": [0, 255, 0]},
        {"m": "set_effect", "ch": 3, "mode": 0x01, "rgb": [0, 0, 255]},
    ])
    add_device("set_effect_effect_base_0", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=0)},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [255, 0, 0]},
        {"m": "set_effect", "ch": 1, "mode": 0x02, "rgb": [0, 255, 0]},
        {"m": "set_effect", "ch": 2, "mode": 0x01, "rgb": [0, 0, 255]},
    ])
    add_device("set_effect_auma0_mb0_slots", [
        mk_device(fw="AUMA0-E6K5", n_argb=0, mb_leds=0),
    ], [
        {"m": "open"},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [10, 20, 30]},
        {"m": "set_effect", "ch": 1, "mode": 0x02, "rgb": [40, 50, 60]},
        {"m": "set_effect", "ch": 19, "mode": 0x01, "rgb": [70, 80, 90]},
        {"m": "set_effect", "ch": 20, "mode": 0x01, "rgb": [100, 110, 120]},
    ])
    add_device("set_effect_auma0_mb6_slots", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [
        {"m": "open"},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [10, 20, 30]},
        {"m": "set_effect", "ch": 13, "mode": 0x01, "rgb": [40, 50, 60]},
        {"m": "set_effect", "ch": 14, "mode": 0x01, "rgb": [70, 80, 90]},
        {"m": "set_effect", "ch": 20, "mode": 0x01, "rgb": [100, 110, 120]},
    ])
    add_device("commit_direct_multi", [mk_device()], [
        {"m": "open"}, {"m": "commit"},
        {"m": "direct", "ch": 0,
         "colors": [[i, (i * 3) % 256, (i * 7) % 256] for i in range(45)]},
        {"m": "direct", "ch": 2, "colors": []},
        {"m": "direct", "ch": 1, "colors": [[255, 255, 255]]},
        {"m": "direct", "ch": 3, "colors": [[1, 2, 3]] * 20},
        {"m": "direct", "ch": 4, "colors": [[4, 5, 6]] * 21},
        {"m": "direct", "ch": 0, "colors": [[9, 8, 7]] * 3},
        {"m": "commit"},
    ])
    add_device("direct_many_60", [mk_device()], [
        {"m": "open"},
        {"m": "direct", "ch": 1, "colors": [[i, i, 255 - i] for i in range(60)]},
        {"m": "direct", "ch": 2, "colors": [[0, 0, 0]] * 20},
        {"m": "direct", "ch": 3, "colors": []},
    ])
    add_device("colors_slots_multi", [mk_device()], [
        {"m": "open"},
        {"m": "colors", "slots": [[0, [255, 0, 0]], [1, [0, 255, 0]],
                                  [19, [0, 0, 255]]]},
        {"m": "colors", "slots": [[20, [1, 2, 3]]]},
        {"m": "colors", "slots": [[-1, [1, 2, 3]], [19, [9, 8, 7]]]},
        {"m": "colors", "slots": []},
    ])
    add_device("colors_mask_high", [mk_device()], [
        {"m": "open"},
        {"m": "colors", "slots": [[8 + i, [(i * 20) % 256, 255 - i, i]]
                                  for i in range(12)]},
    ])

    # ---------------- apply_cfg: moi hieu ung ----------------
    mode_slugs = {
        "Static": "static", "Breathing": "breathing", "Flash": "flash",
        "Color Cycle": "color_cycle", "Rainbow": "rainbow", "Wave": "wave",
        "Chase": "chase", "Chase Fade": "chase_fade", "Nhấp nháy": "nhap_nhay",
        aura_mb.TEMP_MODE: "temp", aura_mb.PRISM_MODE: "prism",
    }
    colors = ["#ff0050", "#00a0ff", "#ff0030", "#00ff60"]
    for idx, (mode, _code, _has_color) in enumerate(aura_mb.EFFECTS):
        slug = mode_slugs[mode]
        port_upd = {
            "g1": {"plug": "argb", "leds": 6, "brightness": [100, 50, 0][idx % 3]},
            "g2": {"plug": "none", "leds": 0, "brightness": 50},
            "g3": {"plug": "argb", "leds": 60, "brightness": 100},
            "g4": {"plug": "none", "leds": 6, "brightness": 0},
        }
        cfg = make_cfg(sync=True, sel=["g1", "g2", "g3", "g4"][idx % 4],
                       all_upd={"mode": mode, "color": colors[idx % 4],
                                "brightness": [100, 50, 0][idx % 3]},
                       port_upd=port_upd)
        add_device(f"apply_cfg_auma0_mode_{slug}", [
            mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
        ], [{"m": "apply_cfg", "cfg": cfg, "only": None, "commit": True}])
        cfg_a3 = make_cfg(sync=True, sel=["g1", "g2", "g3", "g4"][(idx + 1) % 4],
                          all_upd={"mode": mode, "color": colors[(idx + 1) % 4],
                                   "brightness": [0, 50, 100][idx % 3]},
                          port_upd=port_upd,
                          effect_base=None)
        add_device(f"apply_cfg_aula3_mode_{slug}", [mk_device()], [
            {"m": "apply_cfg", "cfg": cfg_a3, "only": None, "commit": True},
        ])

    add_device("apply_cfg_auma0_all_off", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Static"},
                         port_upd=all_ports_upd(off=True)),
         "only": None, "commit": True}])
    add_device("apply_cfg_aula3_all_off", [mk_device()], [
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Chase", "brightness": 50},
                         port_upd=all_ports_upd(off=True, leds=6)),
         "only": None, "commit": True},
    ])

    mixed_ports = {
        "g1": {"mode": aura_mb.TEMP_MODE, "color": "#ff0030", "brightness": 50,
               "leds": 6, "plug": "argb", "off": False, "ch": 0},
        "g2": {"mode": aura_mb.PRISM_MODE, "color": "#00a0ff", "brightness": 100,
               "leds": 0, "plug": "none", "off": False, "ch": 1},
        "g3": {"mode": "Chase", "color": "#00ff60", "brightness": 0,
               "leds": 60, "plug": "argb", "off": False, "ch": 2},
        "g4": {"mode": "Static", "color": "#ff0050", "brightness": 50,
               "leds": 6, "plug": "none", "off": True, "ch": 3},
    }
    add_device("apply_cfg_auma0_mixed_sync_false", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g1", port_upd=mixed_ports),
         "only": None, "commit": True}])
    add_device("apply_cfg_auma0_mixed_only_commit_false", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g2", port_upd=mixed_ports),
         "only": ["g1", "g2"], "commit": False}])
    add_device("apply_cfg_auma0_sync_temp_only_g4", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=True, sel="g4",
                         all_upd={"mode": aura_mb.TEMP_MODE,
                                  "color": "#00a0ff", "brightness": 50},
                         port_upd={
                             "g1": {"leds": 0, "plug": "none"},
                             "g2": {"leds": 6, "plug": "argb"},
                             "g3": {"leds": 60, "plug": "none"},
                             "g4": {"leds": 6, "plug": "argb"},
                         }),
         "only": ["g4"], "commit": True}])
    add_device("apply_cfg_auma0_off_mixed_only", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g2", port_upd={
             "g1": {"mode": "Static", "off": True, "plug": "argb", "leds": 6},
             "g2": {"mode": "Static", "off": False, "plug": "argb", "leds": 6,
                    "brightness": 50},
             "g3": {"mode": "Chase", "off": False, "plug": "none", "leds": 0},
             "g4": {"mode": "Breathing", "off": True, "plug": "none", "leds": 60},
         }), "only": ["g2", "g3"], "commit": True}])
    add_device("apply_cfg_auma0_effect_base_2", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g3", port_upd=mixed_ports,
                         effect_base=2),
         "only": None, "commit": True}])
    add_device("apply_cfg_auma0_effect_base_none", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g1", port_upd=mixed_ports,
                         effect_base=None),
         "only": None, "commit": True}])
    add_device("apply_cfg_auma0_effect_base_0", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g4", port_upd=mixed_ports,
                         effect_base=0),
         "only": None, "commit": True}])
    add_device("apply_cfg_aula3_mixed", [mk_device()], [
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g1", port_upd=mixed_ports),
         "only": None, "commit": True},
    ])
    add_device("apply_cfg_aula3_sync_chase_off", [mk_device()], [
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, sel="g3",
                         all_upd={"mode": "Chase", "color": "#00ff60",
                                  "brightness": 50},
                         port_upd={
                             "g1": {"leds": 6, "plug": "argb"},
                             "g2": {"leds": 0, "plug": "none"},
                             "g3": {"leds": 60, "plug": "argb"},
                             "g4": {"leds": 6, "plug": "none", "off": True},
                         }),
         "only": None, "commit": False},
    ])
    add_device("apply_cfg_aula3_effect_base_2", [mk_device()], [
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g2", port_upd=mixed_ports,
                         effect_base=2),
         "only": None, "commit": True},
    ])
    add_device("apply_cfg_aula3_effect_base_0", [mk_device()], [
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g4", port_upd=mixed_ports,
                         effect_base=0),
         "only": ["g1", "g2"], "commit": True},
    ])
    add_device("apply_cfg_aula3_closed_error", [
        mk_device(),
    ], [{"m": "apply_cfg_aula3", "cfg": make_cfg(sync=False)}])
    add_device("apply_cfg_no_device_error", [], [
        {"m": "apply_cfg", "cfg": make_cfg(sync=True), "only": None,
         "commit": True},
    ])

    # ---------------- sync_cfg ----------------
    add_device("sync_cfg_no_open_base_null", [mk_device()], [
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=None)},
        {"m": "info"},
    ])
    add_device("sync_cfg_no_open_base_2", [mk_device()], [
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=2)},
        {"m": "info"},
    ])
    add_device("sync_cfg_after_open_base_0", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=0)},
        {"m": "info"},
    ])
    add_device("sync_cfg_after_open_base_2", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=2)},
        {"m": "info"},
    ])
    add_device("sync_cfg_after_open_empty_str", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base="")},
        {"m": "info"},
    ])
    add_device("sync_cfg_overwrites_n_and_fw", [
        mk_device(n_argb=4, mb_leds=2),
    ], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": dict(make_cfg(), n_argb=99, fw="OLD",
                                      effect_base="2")},
        {"m": "info"},
    ])

    # ---------------- truy van effect_channel / color_slot ----------------
    query_calls = [{"m": "effect_channel", "ch": c} for c in (0, 1, 2, 3, 4, 5)]
    query_calls += [{"m": "effect_channels", "eff": e}
                    for e in (0, 1, 2, 3, 4, 5, 6)]
    query_calls += [{"m": "color_slot", "ch": c}
                    for c in (0, 1, 18, 19, 20)]
    add_device("queries_before_open", [mk_device()], copy.deepcopy(query_calls))
    add_device("queries_aula3_mb1", [mk_device()],
               [{"m": "open"}] + copy.deepcopy(query_calls))
    add_device("queries_aula3_mb0", [
        mk_device(n_argb=0, mb_leds=0),
    ], [{"m": "open"}] + copy.deepcopy(query_calls))
    add_device("queries_auma0_mb6", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [{"m": "open"}] + copy.deepcopy(query_calls))
    add_device("queries_auma0_mb0", [
        mk_device(fw="AUMA0-E6K5", n_argb=0, mb_leds=0),
    ], [{"m": "open"}] + copy.deepcopy(query_calls))
    add_device("queries_after_base2", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=2)},
        {"m": "effect_channel", "ch": 0},
        {"m": "effect_channel", "ch": 3},
        {"m": "effect_channels", "eff": 2},
        {"m": "effect_channels", "eff": 3},
        {"m": "color_slot", "ch": 0},
        {"m": "color_slot", "ch": 19},
    ])
    add_device("queries_after_base0", [mk_device()], [
        {"m": "open"},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=0)},
        {"m": "effect_channel", "ch": 0},
        {"m": "effect_channels", "eff": 2},
        {"m": "color_slot", "ch": 0},
    ])

    # ---------------- identify + pause_temp ----------------
    add_device("identify_default_opens", [mk_device()], [
        {"m": "identify", "ch": 0},
        {"m": "is_open"}, {"m": "info"},
    ])
    add_device("identify_small_n_after_open", [mk_device()], [
        {"m": "open"}, {"m": "identify", "ch": 2, "n": 5},
        {"m": "info"},
    ])
    add_device("identify_n1", [mk_device()], [
        {"m": "identify", "ch": 1, "n": 1},
    ])
    add_device("identify_error_midway", [
        mk_device(write_results=[None, None, None, None, None,
                                 {"err": "gone", "msg": "fake gone"}]),
    ], [{"m": "identify", "ch": 2, "n": 5}, {"m": "is_open"},
        {"m": "info"}])
    add_device("identify_seteffect_error", [
        mk_device(write_results=[None, None, None, None,
                                 {"err": "busy", "msg": "fake busy"}]),
    ], [{"m": "identify", "ch": 0, "n": 5}, {"m": "info"}])
    add_device("set_pause_temp_toggle", [mk_device()], [
        {"m": "open"},
        {"m": "set_pause_temp", "value": True},
        {"m": "info"},
        {"m": "set_pause_temp", "value": False},
        {"m": "info"},
    ])

    # ---------------- chuoi doi mau / apply_cfg lien tiep ----------------
    add_device("seq_colors_aula3", [mk_device()], [
        {"m": "open"},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [255, 0, 0]},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [0, 255, 0]},
        {"m": "set_effect", "ch": 1, "mode": 0x02, "rgb": [0, 0, 255]},
        {"m": "commit"},
        {"m": "direct", "ch": 0, "colors": [[10, 20, 30]] * 5},
        {"m": "set_effect", "ch": 0, "mode": 0x00, "rgb": [9, 9, 9]},
        {"m": "info"},
        {"m": "commit"},
    ])
    add_device("seq_apply_cfg_twice_auma0", [
        mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6),
    ], [
        {"m": "open"},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Static",
                                             "color": "#ff0000",
                                             "brightness": 100}),
         "only": None, "commit": True},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Breathing",
                                             "color": "#00ff00",
                                             "brightness": 50}),
         "only": None, "commit": True},
        {"m": "info"},
    ])
    add_device("seq_apply_cfg_twice_aula3", [mk_device()], [
        {"m": "open"},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Static",
                                             "color": "#ff0000"}),
         "only": None, "commit": True},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=True, all_upd={"mode": "Wave",
                                             "color": "#0000ff",
                                             "brightness": 50}),
         "only": None, "commit": True},
        {"m": "apply_cfg_aula3",
         "cfg": make_cfg(sync=False, sel="g2", port_upd={
             "g1": {"mode": "Chase", "leds": 6, "plug": "argb"},
             "g2": {"mode": aura_mb.TEMP_MODE, "leds": 60,
                    "plug": "none", "brightness": 50},
             "g3": {"mode": aura_mb.PRISM_MODE, "leds": 0,
                    "plug": "argb", "brightness": 100},
             "g4": {"mode": "Static", "off": True, "plug": "none"},
         })},
        {"m": "sync_cfg", "cfg": make_cfg(effect_base=2)},
        {"m": "info"},
    ])
    add_device("seq_toggle_each_port_off", [mk_device()], [
        {"m": "open"},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g1",
                         port_upd={"g1": {"off": True}}),
         "only": ["g1"], "commit": True},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g2",
                         port_upd={"g2": {"off": True, "plug": "argb"},
                                   "g1": {"plug": "none", "leds": 0}}),
         "only": ["g2"], "commit": False},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g3",
                         port_upd={"g3": {"off": True, "leds": 60,
                                          "plug": "argb"}}),
         "only": ["g3"], "commit": True},
        {"m": "apply_cfg",
         "cfg": make_cfg(sync=False, sel="g4",
                         port_upd={"g4": {"off": True, "leds": 6,
                                          "plug": "none"}}),
         "only": ["g4"], "commit": True},
        {"m": "info"},
    ])
    add_device("closed_commands_error", [mk_device()], [
        {"m": "direct", "ch": 0, "colors": [[1, 2, 3]]},
        {"m": "colors", "slots": [[0, [1, 2, 3]]]},
        {"m": "commit"},
        {"m": "set_effect", "ch": 0, "mode": 0x01, "rgb": [1, 2, 3]},
        {"m": "identify", "ch": 0, "n": 1},
    ])
    add_device("closed_identify_no_device", [], [
        {"m": "identify", "ch": 0, "n": 1},
    ])


# ===========================================================================
# Runner kich ban
# ===========================================================================
RUNNER_SCENARIOS = []


def add_runner(name, cfg, temp_reads=None, alarm_values=DEFAULT, wait_plan=None,
               max_waits=4, device=None, clock_start=0.0,
               clock_step_on_empty_read=0.1):
    if device is None:
        device = mk_device()
    dev = dict(device)
    dev["vid"] = 0x0B05
    scen = {
        "name": name,
        "device": dev,
        "clock_start": float(clock_start),
        "clock_step_on_empty_read": float(clock_step_on_empty_read),
        "cfg": cfg,
        "temp_reads": [None if x is None else float(x)
                       for x in (temp_reads or [])],
    }
    if alarm_values is not DEFAULT:
        scen["alarm_values"] = [bool(x) for x in alarm_values]
    scen["wait_plan"] = [float(x) for x in (wait_plan or [])]
    scen["max_waits"] = int(max_waits)
    RUNNER_SCENARIOS.append(scen)


def build_runner_cases():
    # ---------------- AULA3: sync + tung hieu ung ----------------
    add_runner("run_a3_static_sync", make_cfg(
        sync=True, all_upd={"mode": "Static", "color": "#ff0050",
                            "brightness": 100}),
        wait_plan=[1.0, 1.0, 0.5, 2.0], max_waits=4)
    add_runner("run_a3_static_sync_g4_br50", make_cfg(
        sync=True, sel="g4",
        all_upd={"mode": "Static", "color": "#00a0ff", "brightness": 50},
        port_upd={"g1": {"leds": 6, "plug": "argb"},
                  "g2": {"leds": 0, "plug": "none"},
                  "g3": {"leds": 60, "plug": "argb"},
                  "g4": {"leds": 6, "plug": "none"}}),
        wait_plan=[0.5, 1.0, 1.0, 2.0, 0.2], max_waits=5)
    add_runner("run_a3_static_mixed_brightness", make_cfg(
        sync=False, sel="g2", port_upd={
            "g1": {"mode": "Static", "color": "#ff0000", "brightness": 0,
                   "leds": 6, "plug": "argb"},
            "g2": {"mode": "Static", "color": "#00ff00", "brightness": 50,
                   "leds": 0, "plug": "none"},
            "g3": {"mode": "Static", "color": "#0000ff", "brightness": 100,
                   "leds": 60, "plug": "argb", "off": True},
            "g4": {"mode": "Static", "color": "#ffffff", "brightness": 100,
                   "leds": 0, "plug": "argb"},
        }), wait_plan=[1.0, 1.0, 0.5, 2.0, 1.0], max_waits=5)
    add_runner("run_a3_all_off_break", make_cfg(
        sync=True, all_upd={"mode": "Static"},
        port_upd=all_ports_upd(off=True)),
        wait_plan=[1.0, 1.0, 1.0], max_waits=3)

    dyn_wait = [0.5, 0.05, 1.0, 0.05, 2.0, 0.1]
    for idx, mode in enumerate(["Breathing", "Flash", "Chase", "Chase Fade",
                                "Nhấp nháy", "Rainbow", "Wave", "Color Cycle"]):
        add_runner(f"run_a3_sync_{mode_slug(mode)}", make_cfg(
            sync=True, sel=["g1", "g2", "g3", "g4"][idx % 4],
            all_upd={"mode": mode, "color": "#ff0050",
                     "brightness": [100, 50, 0][idx % 3]},
            port_upd={
                "g1": {"leds": 6, "plug": "argb"},
                "g2": {"leds": 0, "plug": "none"},
                "g3": {"leds": 60, "plug": "argb"},
                "g4": {"leds": 6, "plug": "none"},
            }),
            wait_plan=dyn_wait[:5] if idx % 2 else dyn_wait,
            max_waits=6)

    add_runner("run_a3_mix_static_chase_off", make_cfg(
        sync=False, sel="g3", port_upd={
            "g1": {"mode": "Static", "color": "#ff0050"},
            "g2": {"mode": "Chase", "color": "#00ff60", "leds": 6},
            "g3": {"mode": "Breathing", "color": "#00a0ff", "leds": 60},
            "g4": {"mode": "Static", "off": True, "plug": "none"},
        }), wait_plan=[0.05, 0.05, 1.0, 0.05, 1.5, 0.1], max_waits=6)
    add_runner("run_a3_mix_temp_static_chase", make_cfg(
        sync=False, sel="g1", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "leds": 6, "plug": "argb",
                   "brightness": 100},
            "g2": {"mode": "Static", "color": "#ff0000", "brightness": 50},
            "g3": {"mode": "Chase", "color": "#0000ff", "leds": 60,
                   "brightness": 0},
            "g4": {"mode": "Static", "off": True, "plug": "none"},
        }), temp_reads=[34.0, 45.0, 60.0, 80.0, 95.0, None],
        wait_plan=[0.5, 0.5, 1.0, 0.05, 2.0, 0.5, 1.0, 0.05], max_waits=8)
    add_runner("run_a3_mix_prism_temp_static", make_cfg(
        sync=False, sel="g2", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "leds": 6, "plug": "argb"},
            "g2": {"mode": aura_mb.PRISM_MODE, "leds": 60, "plug": "argb",
                   "brightness": 50},
            "g3": {"mode": "Static", "color": "#00ff00", "off": True},
            "g4": {"mode": "Static", "color": "#ff00ff", "brightness": 100},
        }), temp_reads=[45.0, 60.0, 80.0, 80.0, 95.0],
        wait_plan=[0.05, 0.05, 2.0, 0.05, 0.05, 0.5], max_waits=6)

    # ---------------- AULA3: TEMP_MODE nhieu nguon / smooth / interval ----------------
    add_runner("run_a3_temp_cpu_multi", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.35}),
        temp_reads=[20.0, 34.0, 45.0, 60.0, 80.0, 95.0],
        wait_plan=[0.4, 0.5, 0.6, 2.0, 0.3, 1.0, 0.5, 31.0], max_waits=8)
    add_runner("run_a3_temp_gpu_smooth0", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 50},
        temp_upd={"source": "gpu", "interval": 1.0, "smooth": 0.0}),
        temp_reads=[34.0, 60.0, 80.0, 95.0, 45.0, 20.0],
        wait_plan=[1.0, 1.0, 1.0, 31.0, 2.0, 1.0, 0.5], max_waits=7)
    add_runner("run_a3_temp_max_smooth1_interval2", make_cfg(
        sync=True, sel="g3",
        all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "max", "interval": 2.0, "smooth": 1.0,
                  "t_low": 30.0, "t_high": 90.0}),
        temp_reads=[20.0, 34.0, 45.0, 60.0, 80.0, 95.0],
        wait_plan=[2.0, 2.0, 31.0, 2.0, 2.0, 1.0], max_waits=6)
    add_runner("run_a3_temp_null_then_recover", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.35}),
        temp_reads=[None, None, 34.0, None, 60.0, 80.0],
        wait_plan=[0.5] * 8, max_waits=8)
    add_runner("run_a3_temp_smooth_005", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.05}),
        temp_reads=[20.0, 80.0, 20.0, 80.0, 95.0],
        wait_plan=[0.5, 0.5, 0.5, 31.0, 0.5, 0.5], max_waits=6)
    add_runner("run_a3_temp_smooth_0_interval1", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 1.0, "smooth": 0.0}),
        temp_reads=[20.0, 45.0, 60.0, 80.0, 95.0],
        wait_plan=[1.0, 1.0, 1.0, 1.0, 1.0], max_waits=5)
    add_runner("run_a3_temp_smooth_1_interval1", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 1.0, "smooth": 1.0}),
        temp_reads=[20.0, 45.0, 60.0, 80.0, 95.0],
        wait_plan=[1.0, 1.0, 1.0, 1.0, 1.0], max_waits=5)
    add_runner("run_a3_temp_refresh_30s", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.35}),
        temp_reads=[45.0, 45.0, 45.0, 45.0, 45.0],
        wait_plan=[0.5, 0.5, 31.0, 0.5, 0.5], max_waits=5)

    # ---------------- AULA3: PRISM / alarm / water ----------------
    add_runner("run_a3_prism_sync", make_cfg(
        sync=True, all_upd={"mode": aura_mb.PRISM_MODE, "brightness": 100},
        port_upd={"g1": {"leds": 6}, "g2": {"leds": 0},
                  "g3": {"leds": 60}, "g4": {"leds": 6}}),
        wait_plan=[0.05, 0.05, 0.5, 0.05, 0.05, 1.0], max_waits=6)
    add_runner("run_a3_prism_mixed_br", make_cfg(
        sync=False, sel="g1", port_upd={
            "g1": {"mode": aura_mb.PRISM_MODE, "leds": 60, "plug": "argb",
                   "brightness": 50},
            "g2": {"mode": aura_mb.PRISM_MODE, "leds": 0, "plug": "none",
                   "brightness": 0},
            "g3": {"mode": "Static", "off": True, "plug": "none"},
            "g4": {"mode": "Static", "color": "#ff0050", "brightness": 100},
        }), wait_plan=[0.05, 0.05, 0.05, 0.05, 0.05, 0.05], max_waits=6)
    add_runner("run_a3_water_alarm_flash", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 0.3, "smooth": 0.35,
                  "t_low": 28.0, "t_high": 40.0, "alarm_flash": True}),
        temp_reads=[30.0, 30.0, 30.0, 32.0, 35.0, 36.0],
        alarm_values=[True, True, False, True, False, False],
        wait_plan=[0.2] * 6, max_waits=6)
    add_runner("run_a3_water_alarm_alternate", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 0.3, "smooth": 0.35,
                  "t_low": 28.0, "t_high": 40.0, "alarm_flash": True}),
        temp_reads=[30.0, 34.0, 40.0],
        alarm_values=[True, False, True, False, False],
        wait_plan=[0.3] * 5, max_waits=5)
    add_runner("run_a3_water_alarm_flash_false", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 0.3, "smooth": 0.35,
                  "t_low": 28.0, "t_high": 40.0, "alarm_flash": False}),
        temp_reads=[30.0, 34.0, 40.0],
        alarm_values=[True, True, True], wait_plan=[0.3] * 4, max_waits=4)
    add_runner("run_a3_cpu_alarm_true_no_flash", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.35,
                  "alarm_flash": True}),
        temp_reads=[34.0, 45.0, 60.0, 80.0],
        alarm_values=[True, True, True, True],
        wait_plan=[0.4] * 4, max_waits=4)
    add_runner("run_a3_water_no_alarm", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 0.3, "smooth": 0.35,
                  "t_low": 28.0, "t_high": 40.0, "alarm_flash": True}),
        temp_reads=[30.0, 34.0, 40.0, 45.0],
        wait_plan=[0.4] * 4, max_waits=4)
    add_runner("run_a3_water_alarm_prism", make_cfg(
        sync=True, all_upd={"mode": aura_mb.PRISM_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 1.0,
                  "alarm_flash": True}),
        alarm_values=[True, True, False],
        wait_plan=[0.05, 0.05, 0.05], max_waits=3)

    # ---------------- AUMA0 ----------------
    dev_au0_mb6 = mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6)
    dev_au0_mb1 = mk_device(fw="AUMA0-E6K5", n_argb=5, mb_leds=1)
    dev_au0_mb0 = mk_device(fw="AUMA0-E6K5", n_argb=0, mb_leds=0)
    add_runner("run_au0_temp_sync_mb6", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 1.0, "smooth": 0.35},
        port_upd={"g1": {"leds": 6}, "g2": {"leds": 0},
                  "g3": {"leds": 60}, "g4": {"leds": 6}}),
        temp_reads=[34.0, 45.0, 60.0, 80.0, 95.0],
        wait_plan=[1.0, 1.0, 31.0, 1.0, 1.0], max_waits=5,
        device=dev_au0_mb6)
    add_runner("run_au0_prism_sync_mb1", make_cfg(
        sync=True, all_upd={"mode": aura_mb.PRISM_MODE, "brightness": 100}),
        wait_plan=[0.05, 0.05, 0.5, 0.05, 0.05], max_waits=5,
        device=dev_au0_mb1)
    add_runner("run_au0_temp_prism_mix_mb6", make_cfg(
        sync=False, sel="g2", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "leds": 6, "plug": "argb"},
            "g2": {"mode": aura_mb.PRISM_MODE, "leds": 60, "plug": "argb"},
            "g3": {"mode": "Static", "color": "#ff0000", "leds": 0},
            "g4": {"mode": "Chase", "off": True, "plug": "none"},
        }), temp_reads=[45.0, 60.0, 80.0, 80.0, 95.0],
        wait_plan=[0.05, 0.05, 2.0, 0.05, 0.05], max_waits=5,
        device=dev_au0_mb6)
    add_runner("run_au0_darken_pairs_mb1", make_cfg(
        sync=False, sel="g1", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "ch": 0, "leds": 6,
                   "plug": "argb"},
            "g2": {"mode": aura_mb.PRISM_MODE, "ch": 1, "leds": 60,
                   "plug": "argb"},
            "g3": {"mode": "Static", "ch": 0, "color": "#00ff00",
                   "brightness": 50, "leds": 0, "plug": "none"},
            "g4": {"mode": "Static", "ch": 1, "off": True, "plug": "none"},
        }), temp_reads=[45.0, 60.0, 80.0, 95.0],
        wait_plan=[0.05, 0.05, 0.05, 0.05], max_waits=4,
        device=dev_au0_mb1)
    add_runner("run_au0_darken_pairs_mb0", make_cfg(
        sync=False, sel="g1", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "ch": 0, "leds": 0,
                   "plug": "none"},
            "g2": {"mode": aura_mb.PRISM_MODE, "ch": 1, "leds": 0,
                   "plug": "none"},
            "g3": {"mode": "Static", "ch": 0, "color": "#ff00ff",
                   "brightness": 100, "leds": 6, "plug": "argb"},
            "g4": {"mode": "Static", "ch": 1, "off": True, "plug": "argb"},
        }), temp_reads=[45.0, 60.0, 80.0, 95.0],
        wait_plan=[0.05, 0.05, 0.05, 0.05], max_waits=4,
        device=dev_au0_mb0)
    add_runner("run_au0_all_off_break", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE},
        port_upd=all_ports_upd(off=True)),
        wait_plan=[1.0, 1.0, 1.0], max_waits=3, device=dev_au0_mb6)
    add_runner("run_au0_static_break", make_cfg(
        sync=True, all_upd={"mode": "Static", "color": "#ff0000"}),
        wait_plan=[1.0, 1.0, 1.0], max_waits=3, device=dev_au0_mb6)
    add_runner("run_au0_shared_channel_mb6", make_cfg(
        sync=False, sel="g2", port_upd={
            "g1": {"mode": aura_mb.TEMP_MODE, "ch": 1, "leds": 6},
            "g2": {"mode": aura_mb.PRISM_MODE, "ch": 1, "leds": 60},
            "g3": {"mode": "Static", "ch": 1, "off": True},
            "g4": {"mode": "Static", "ch": 1, "color": "#00a0ff",
                   "brightness": 50, "leds": 0},
        }), temp_reads=[45.0, 60.0, 80.0],
        wait_plan=[0.05, 0.05, 0.05, 0.05], max_waits=4,
        device=dev_au0_mb6)
    add_runner("run_au0_temp_mb6_null_recover", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "gpu", "interval": 1.0, "smooth": 0.35}),
        temp_reads=[None, 34.0, 45.0, None, 60.0, 80.0],
        wait_plan=[1.0] * 6, max_waits=6, device=dev_au0_mb6)
    add_runner("run_au0_water_alarm_flash", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "water", "interval": 0.3, "smooth": 0.35,
                  "t_low": 28.0, "t_high": 40.0, "alarm_flash": True}),
        temp_reads=[30.0, 34.0, 40.0, 45.0, 50.0],
        alarm_values=[True, False, True, False, False],
        wait_plan=[0.1, 0.1, 0.1, 0.1, 0.1], max_waits=5,
        device=dev_au0_mb6)
    add_runner("run_au0_temp_interval2_smooth005", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 50},
        temp_upd={"source": "cpu", "interval": 2.0, "smooth": 0.05}),
        temp_reads=[20.0, 80.0, 95.0, 60.0],
        wait_plan=[2.0, 2.0, 31.0, 2.0, 2.0], max_waits=5,
        device=dev_au0_mb6)
    add_runner("run_au0_all_ports_same_ch_mb6", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 1.0},
        port_upd=all_ports_upd(ch=2, leds=6, plug="argb")),
        temp_reads=[34.0, 60.0, 80.0, 95.0],
        wait_plan=[1.0, 31.0, 1.0, 1.0], max_waits=4,
        device=dev_au0_mb6)

    # ---------------- loi / close / reopen ----------------
    add_runner("run_a3_write_err_four_then_reopen", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0] * 10,
        wait_plan=[31.0, 31.0, 31.0, 31.0, 2.0, 2.0, 0.3], max_waits=7,
        device=mk_device(write_results=[
            None, None,
            {"err": "gone", "msg": "fake gone"},
            {"err": "busy", "msg": "fake busy"},
            {"err": "timeout", "msg": "fake timeout"},
            {"err": "other", "msg": "fake other"},
        ]))
    add_runner("run_a3_open_error_once_then_ok", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0, 45.0, 60.0, 80.0],
        wait_plan=[1.5, 0.5, 0.5, 0.5], max_waits=4,
        device=mk_device(open_error="busy", open_error_msg="fake open busy",
                         open_error_once=True))
    add_runner("run_a3_open_error_always", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0] * 10,
        wait_plan=[2.0, 5.0, 10.0, 20.0, 1.0], max_waits=5,
        device=mk_device(open_error="other", open_error_msg="fake open"))
    add_runner("run_a3_table_null_retry", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0, 45.0, 60.0],
        wait_plan=[2.0, 5.0, 1.0], max_waits=3,
        device=mk_device(table_reply=None), clock_step_on_empty_read=0.25)
    add_runner("run_a3_fw_null_retry", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0, 45.0, 60.0],
        wait_plan=[2.0, 3.0, 1.0], max_waits=3,
        device=mk_device(fw_reply=None), clock_step_on_empty_read=0.25)
    add_runner("run_au0_two_errors_then_ok", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0, 45.0, 60.0, 80.0],
        wait_plan=[31.0, 31.0, 1.0, 1.0], max_waits=4,
        device=mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6,
                         write_results=[None, None,
                                        {"err": "gone", "msg": "fake gone"},
                                        {"err": "busy", "msg": "fake busy"}]))
    add_runner("run_au0_write_err_four_then_reopen", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0] * 10,
        wait_plan=[31.0, 31.0, 31.0, 31.0, 2.0, 2.0], max_waits=6,
        device=mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6,
                         write_results=[
                             None, None,
                             {"err": "gone", "msg": "fake gone"},
                             {"err": "busy", "msg": "fake busy"},
                             {"err": "timeout", "msg": "fake timeout"},
                             {"err": "other", "msg": "fake other"},
                         ]))
    add_runner("run_au0_open_error_once", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3}),
        temp_reads=[34.0, 45.0, 60.0],
        wait_plan=[1.5, 1.0, 1.0], max_waits=3,
        device=mk_device(fw="AUMA0-E6K5", n_argb=2, mb_leds=6,
                         open_error="gone", open_error_msg="fake open gone",
                         open_error_once=True))
    add_runner("run_a3_temp_refresh_after_null", make_cfg(
        sync=True, all_upd={"mode": aura_mb.TEMP_MODE, "brightness": 100},
        temp_upd={"source": "cpu", "interval": 0.3, "smooth": 0.35}),
        temp_reads=[None, None, None, 50.0, 60.0, 70.0, 80.0],
        wait_plan=[0.5, 1.0, 2.0, 0.5, 1.0, 0.5, 2.0], max_waits=7)


def mode_slug(mode):
    return {
        "Static": "static", "Breathing": "breathing", "Flash": "flash",
        "Color Cycle": "color_cycle", "Rainbow": "rainbow", "Wave": "wave",
        "Chase": "chase", "Chase Fade": "chase_fade", "Nhấp nháy": "nhap_nhay",
        aura_mb.TEMP_MODE: "temp", aura_mb.PRISM_MODE: "prism",
    }.get(mode, "mode")


# ===========================================================================
# Kich ban dynamic lighting
# ===========================================================================
DL_SCENARIOS = []


def add_dl(name, entries, raise_at=None):
    DL_SCENARIOS.append({"name": name, "entries": entries,
                         "raise_at": raise_at})


def dl_val(t, v=DEFAULT, msg=DEFAULT):
    d = {"t": t}
    if v is not DEFAULT:
        d["v"] = v
    if msg is not DEFAULT:
        d["msg"] = msg
    return d


def build_dl_cases():
    P = aura_mb.LIGHTING_REG_PATH
    DEVS = P + "\\Devices"
    AURA = "HID\\VID_0B05&PID_1BED"
    AURA_LOW = "hid\\vid_0b05&pid_1bed"
    AURA_MIX = "xx_vId_0b05&PID_1bed_yy"
    OTHER = "USB\\VID_1234&PID_5678"
    K = DEVS + "\\" + AURA
    K_LOW = DEVS + "\\" + AURA_LOW
    K_MIX = DEVS + "\\" + AURA_MIX
    K_OTHER = DEVS + "\\" + OTHER

    def base(entries, name, raise_at=None):
        add_dl(name, entries, raise_at)

    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_enabled_true")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 0)},
    ], "dl_top_zero")
    base([], "dl_missing_all")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("none")},
    ], "dl_top_none")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("bool", True)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_top_bool_true")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("bool", False)},
    ], "dl_top_bool_false")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("float", 1.0)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_top_float_one")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("str", "1")},
    ], "dl_top_str_one")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA_LOW])},
        {"path": K_LOW, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_names_lowercase")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA_MIX])},
        {"path": K_MIX, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_names_mixedcase")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [OTHER])},
    ], "dl_names_no_aura")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [])},
    ], "dl_names_empty")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("none")},
    ], "dl_names_none")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("str", AURA)},
    ], "dl_names_str")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("int", 5)},
    ], "dl_names_int")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [123, None, AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_names_items_nonstr")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA, "AURA2"])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 0)},
        {"path": DEVS + "\\AURA2", "name": "AmbientLightingEnabled",
         "value": dl_val("int", 1)},
    ], "dl_dev_value_zero_then_one")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("none")},
    ], "dl_dev_value_none")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("bool", True)},
    ], "dl_dev_value_true")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("str", "1")},
    ], "dl_dev_value_str")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("float", 1.0)},
    ], "dl_dev_value_float")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
    ], "dl_dev_missing")

    base([
        {"path": P, "name": "AmbientLightingEnabled",
         "value": dl_val("raise", msg="enabled read fails")},
    ], "dl_raise_call0", raise_at=0)
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_raise_call1", raise_at=1)
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled",
         "value": dl_val("raise", msg="device read fails")},
    ], "dl_raise_call2", raise_at=2)
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA, "AURA2"])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 0)},
        {"path": DEVS + "\\AURA2", "name": "AmbientLightingEnabled",
         "value": dl_val("raise", msg="second device read fails")},
    ], "dl_raise_call3", raise_at=3)
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled",
         "value": dl_val("raise", msg="device raise no flag")},
    ], "dl_value_raise_without_raise_at")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("other")},
    ], "dl_other_top")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("other")},
    ], "dl_other_dev_value")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [OTHER, AURA])},
        {"path": K_OTHER, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_other_before_aura")
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
    ], "dl_raise_at_none", raise_at=None)
    base([
        {"path": P, "name": "AmbientLightingEnabled", "value": dl_val("int", 1)},
        {"path": DEVS, "name": None, "value": dl_val("names", [AURA, "AURA2"])},
        {"path": K, "name": "AmbientLightingEnabled", "value": dl_val("int", 0)},
        {"path": DEVS + "\\AURA2", "name": "AmbientLightingEnabled",
         "value": dl_val("int", 0)},
    ], "dl_two_aura_all_zero")


# ===========================================================================
# Kich ban ngau nhien theo seed (mau, so LED, kenh, cong, che do, nhiet, loi)
# ===========================================================================
RAND_MODES = [m for m, _, _ in aura_mb.EFFECTS]
RAND_MODES_CODE = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x07, 0x09, 0x0B, 0x0D, 0xFF]
RAND_LEDS = [0, 1, 6, 12, 20, 60]
RAND_BRIGHT = [0, 10, 25, 50, 75, 100]
RAND_WAIT = [0.05, 0.2, 0.5, 1.0, 2.0, 5.0, 35.0]
RAND_LEN = [0, 1, 5, 19, 20, 21, 39, 40, 45, 60, 61]

def _rnd_hex(rng):
    return "#%02x%02x%02x" % (rng.randrange(256), rng.randrange(256),
                              rng.randrange(256))

def _rnd_rgb(rng):
    return [rng.randrange(256), rng.randrange(256), rng.randrange(256)]

def _rnd_port(rng, p):
    return {
        "label": "",
        "plug": rng.choice(["argb", "none"]),
        "leds": rng.choice(RAND_LEDS),
        "ch": rng.choice([p["ch"], p["ch"], rng.randrange(0, 6)]),
        "mode": rng.choice(RAND_MODES),
        "color": _rnd_hex(rng),
        "brightness": rng.choice(RAND_BRIGHT),
        "off": rng.random() < 0.25,
    }

def _rnd_cfg(rng):
    m = aura_mb.default_cfg()
    m["sync"] = rng.random() < 0.5
    m["sel"] = rng.choice([p["id"] for p in aura_mb.PORTS])
    m["all"] = {
        "mode": rng.choice(RAND_MODES),
        "color": _rnd_hex(rng),
        "brightness": rng.choice(RAND_BRIGHT),
    }
    m["ports"] = {p["id"]: _rnd_port(rng, p) for p in aura_mb.PORTS}
    lo = rng.choice([30.0, 40.0, 45.0, 50.0])
    hi = lo + rng.choice([20.0, 30.0, 35.0])
    m["temp"].update({
        "colors": [_rnd_hex(rng), _rnd_hex(rng), _rnd_hex(rng)],
        "t_low": lo,
        "t_high": hi,
        "interval": 1.0,
        "smooth": 0.35,
        "source": rng.choice(list(aura_mb.TEMP_SOURCES)),
        "alarm_flash": rng.random() < 0.5,
    })
    return m

def _rnd_write_results(rng, count, what):
    out = []
    for _ in range(count):
        if rng.random() < 0.45:
            out.append({"err": rng.choice(["timeout", "gone", "other"]),
                        "msg": f"lỗi {what} ngẫu nhiên {rng.randrange(1000)}"})
        else:
            out.append({"n": rng.choice([0, 1, 10, 30, 64, 65])})
    return out

def build_random_device_cases(rng, count=32):
    for i in range(count):
        ndev = rng.choice([1, 1, 2, 3])
        devices = []
        for j in range(ndev):
            fw = rng.choice(["AULA3-AR36-0106", "AULA3-AR36-0106",
                             "AUMA0-E6K5", "AUMA0-R9Z1", "AULA2-BD01"])
            open_error = None
            open_msg = None
            if rng.random() < 0.15:
                open_error = rng.choice(["not_found", "busy", "gone", "other",
                                         "timeout"])
                open_msg = f"lỗi mở ngẫu nhiên {rng.randrange(1000)}"
            devices.append(mk_device(
                path=f"rndp{i}_{j}",
                pid=rng.choice([0x1BED, 0x1AA6, 0x19AF, 0x18F3, 0x1D93, 0x1234]),
                usage_page=rng.choice([0xFF72, 0xFF72, 0x0001]),
                usage=rng.choice([0x00A1, 0x0001]),
                interface_number=rng.choice([0, 2]),
                fw=fw,
                n_argb=rng.randrange(0, 9),
                mb_leds=rng.choice([0, 1, 2, 6]),
                open_error=open_error,
                open_error_msg=open_msg,
                open_error_once=rng.random() < 0.3,
                write_results=_rnd_write_results(rng, rng.randrange(0, 8), "thiết bị"),
            ))
        calls = []
        if rng.random() < 0.85:
            calls.append({"m": "open"})
        if rng.random() < 0.3:
            calls.append({"m": "candidates"})
        port_ids = [p["id"] for p in aura_mb.PORTS]
        for _ in range(rng.randrange(4, 11)):
            kind = rng.choice([
                "set_effect", "set_effect", "direct", "direct", "colors",
                "commit", "apply_cfg", "apply_cfg", "apply_cfg_aula3",
                "sync_cfg", "identify", "info", "info", "write",
                "effect_channel", "effect_channels", "color_slot",
                "set_pause_temp", "ask", "close", "open",
            ])
            if kind == "set_effect":
                calls.append({"m": "set_effect",
                              "ch": rng.randrange(0, 8),
                              "mode": rng.choice(RAND_MODES_CODE),
                              "rgb": _rnd_rgb(rng)})
            elif kind == "direct":
                calls.append({"m": "direct",
                              "ch": rng.randrange(0, 6),
                              "colors": [_rnd_rgb(rng)
                                         for _ in range(rng.choice(RAND_LEN))]})
            elif kind == "colors":
                calls.append({"m": "colors", "slots": [
                    [rng.choice([-1, 0, 1, 5, 19, 20, rng.randrange(0, 21)]),
                     _rnd_rgb(rng)]
                    for _ in range(rng.randrange(1, 6))]})
            elif kind == "apply_cfg":
                only = None
                if rng.random() < 0.5:
                    only = rng.sample(port_ids, rng.randrange(1, 5))
                calls.append({"m": "apply_cfg", "cfg": _rnd_cfg(rng),
                              "only": only, "commit": rng.random() < 0.7})
            elif kind == "apply_cfg_aula3":
                calls.append({"m": "apply_cfg_aula3", "cfg": _rnd_cfg(rng)})
            elif kind == "sync_cfg":
                calls.append({"m": "sync_cfg", "cfg": _rnd_cfg(rng)})
            elif kind == "identify":
                calls.append({"m": "identify", "ch": rng.randrange(0, 6),
                              "n": rng.choice([1, 2, 5, 20, 21])})
            elif kind == "write":
                calls.append({"m": "write", "body": [
                    rng.choice([0x00, 0x01, 0x35, 0x36, 0x3F, 0x40, 0x55, 0xFF])
                    for _ in range(rng.randrange(1, 9))]})
            elif kind == "ask":
                calls.append({"m": "ask", "cmd": rng.choice([0x82, 0xB0, 0x99]),
                              "reply": rng.choice([0x02, 0x30, 0x99]),
                              "timeout": rng.choice([50, 120, 300])})
            elif kind == "effect_channel":
                calls.append({"m": "effect_channel", "ch": rng.randrange(0, 8)})
            elif kind == "effect_channels":
                calls.append({"m": "effect_channels", "eff": rng.randrange(0, 8)})
            elif kind == "color_slot":
                calls.append({"m": "color_slot", "ch": rng.randrange(0, 8)})
            elif kind == "set_pause_temp":
                calls.append({"m": "set_pause_temp",
                              "value": rng.random() < 0.5})
            else:
                calls.append({"m": kind})
        add_device(f"rnd_dev_{i:02d}", devices, calls,
                   clock_start=rng.choice([0.0, 1.5, 12.5]),
                   clock_step_on_empty_read=rng.choice([0.05, 0.1, 0.2]))

def build_random_runner_cases(rng, count=24):
    for i in range(count):
        cfg = _rnd_cfg(rng)
        if rng.random() < 0.5:
            cfg["sync"] = True
        fw = rng.choice(["AULA3-AR36-0106", "AULA3-AR36-0106", "AUMA0-E6K5"])
        device = mk_device(
            path=f"rndrun{i}",
            fw=fw,
            n_argb=rng.randrange(0, 7),
            mb_leds=rng.choice([0, 1, 2, 6]),
            write_results=_rnd_write_results(rng, rng.randrange(0, 7), "runner"),
        )
        temps = []
        for _ in range(rng.randrange(2, 9)):
            if rng.random() < 0.2:
                temps.append(None)
            else:
                temps.append(round(rng.uniform(25.0, 95.0), 1))
        waits = [rng.choice(RAND_WAIT) for _ in range(rng.randrange(1, 7))]
        max_waits = rng.randrange(1, 7)
        alarm_values = [rng.random() < 0.3 for _ in range(rng.randrange(0, 4))]
        add_runner(f"rnd_run_{i:02d}", cfg, temp_reads=temps,
                   alarm_values=alarm_values, wait_plan=waits,
                   max_waits=max_waits, device=device,
                   clock_start=rng.choice([0.0, 3.25, 100.0]),
                   clock_step_on_empty_read=rng.choice([0.05, 0.1, 0.2]))

def build_random_dl_cases(rng, count=14):
    P = aura_mb.LIGHTING_REG_PATH
    DEVS = P + "\\Devices"
    names_pool = [
        "HID\\VID_0B05&PID_1BED",
        "hid\\vid_0b05&pid_1bed",
        "xx_vId_0b05&PID_1bed_yy",
        "USB\\VID_1234&PID_5678",
        "HID\\VID_0B05&PID_1BED",
    ]
    def rnd_val():
        t = rng.choice(["int", "int", "bool", "float", "str", "none",
                        "other", "raise"])
        if t == "int":
            return dl_val("int", rng.choice([0, 1, 1, 2, -1]))
        if t == "bool":
            return dl_val("bool", rng.random() < 0.5)
        if t == "float":
            return dl_val("float", rng.choice([0.0, 1.0, 1.0, 2.5]))
        if t == "str":
            return dl_val("str", rng.choice(["0", "1", "true", ""]))
        if t == "none":
            return dl_val("none")
        if t == "other":
            return dl_val("other")
        return dl_val("raise", msg=f"lỗi registry ngẫu nhiên {rng.randrange(1000)}")
    for i in range(count):
        entries = []
        if rng.random() < 0.95:
            entries.append({"path": P, "name": "AmbientLightingEnabled",
                            "value": rnd_val()})
        if rng.random() < 0.85:
            names = []
            for _ in range(rng.randrange(1, 4)):
                nm = rng.choice(names_pool)
                if nm not in names:
                    names.append(nm)
            entries.append({"path": DEVS, "name": None,
                            "value": dl_val("names", names)})
            for nm in names:
                if rng.random() < 0.85:
                    entries.append({
                        "path": DEVS + "\\" + nm,
                        "name": "AmbientLightingEnabled",
                        "value": rnd_val(),
                    })
        raise_at = None
        if rng.random() < 0.2:
            raise_at = rng.randrange(0, 4)
        add_dl(f"rnd_dl_{i:02d}", entries, raise_at=raise_at)

# ===========================================================================
# Chay kich ban
# ===========================================================================
def run_device_scenario(scen):
    clock = FakeClock(scen.get("clock_start", 0.0),
                      scen.get("clock_step_on_empty_read", 0.1))
    ops = []
    logger = []
    results = []
    devices = scen["devices"]
    fake_hid = FakeHidModule(devices, clock, clock.step, ops)
    with mock.patch.dict(sys.modules, {"hid": fake_hid}), patched_time(clock):
        a = aura_mb.AuraMainboard(log=logger.append)
        for call in scen["calls"]:
            m = call["m"]
            try:
                if m == "candidates":
                    val = a.candidates()
                elif m == "open":
                    val = a.open()
                elif m == "close":
                    val = a.close()
                elif m == "is_open":
                    val = bool(a.is_open)
                elif m == "info":
                    val = {"fw": a.fw, "n_argb": int(a.n_argb),
                           "mb_leds": int(a.mb_leds),
                           "table_hex": a.table_hex(),
                           "effect_base": a.effect_base, "pid": a.pid}
                elif m == "write":
                    val = a._write(list(call["body"]))
                elif m == "ask":
                    val = a._ask(call["cmd"], call["reply"],
                                 call.get("timeout", 600))
                elif m == "set_effect":
                    val = a.set_effect(call["ch"], call["mode"],
                                       tuple(call["rgb"]))
                elif m == "commit":
                    val = a.commit()
                elif m == "direct":
                    val = a.direct(call["ch"],
                                   [tuple(c) for c in call["colors"]])
                elif m == "colors":
                    val = a._colors([(slot, tuple(rgb))
                                     for slot, rgb in call["slots"]])
                elif m == "apply_cfg":
                    cfg = copy.deepcopy(call["cfg"])
                    val = a.apply_cfg(cfg, only=call.get("only"),
                                      commit=bool(call.get("commit", True)))
                    val = {"lines": val, "cfg": cfg}
                elif m == "apply_cfg_aula3":
                    val = a._apply_cfg_aula3(copy.deepcopy(call["cfg"]))
                elif m == "sync_cfg":
                    cfg = copy.deepcopy(call["cfg"])
                    a.sync_cfg(cfg)
                    val = {"cfg": cfg, "effect_base": a.effect_base}
                elif m == "identify":
                    val = a.identify(call["ch"], n=call.get("n", 60))
                elif m == "effect_channel":
                    val = a.effect_channel(call["ch"])
                elif m == "effect_channels":
                    val = a.effect_channels(call["eff"])
                elif m == "color_slot":
                    val = a.color_slot(call["ch"])
                elif m == "set_pause_temp":
                    a.pause_temp = bool(call["value"])
                    val = None
                else:
                    raise AssertionError(f"method lạ: {m!r}")
                results.append({"m": m, "ok": enc(val)})
            except Exception as exc:  # noqa: BLE001 - ghi dung ten lop loi Python
                results.append({"m": m, "err": type(exc).__name__,
                                "msg": str(exc)})
        a.close()
        state = aura_state(a)
    return {
        "results": results,
        "logger": list(logger),
        "ops": ops,
        "sleeps": list(clock.sleeps),
        "clock": clock.monotonic(),
        "state": state,
    }


def run_runner_scenario(scen):
    clock = FakeClock(scen.get("clock_start", 0.0),
                      scen.get("clock_step_on_empty_read", 0.1))
    ops = []
    logger = []
    samples = []
    read_calls = []
    alarm_calls = []
    waits = []
    cfg = copy.deepcopy(scen["cfg"])
    temp_reads = list(scen.get("temp_reads") or [])
    fake_hid = FakeHidModule([scen["device"]], clock, clock.step, ops)

    def read_temp(src):
        i = len(read_calls)
        v = temp_reads[i] if i < len(temp_reads) else (
            temp_reads[-1] if temp_reads else None)
        read_calls.append({"source": src, "value": enc(v)})
        return v

    water_alarm = None
    if "alarm_values" in scen:
        avals = list(scen["alarm_values"])

        def alarm():
            i = len(alarm_calls)
            v = avals[i] if i < len(avals) else False
            alarm_calls.append(bool(v))
            return v
        water_alarm = alarm

    def on_sample(t, ema, rgb, source, alarm):
        samples.append({"t": enc(t), "ema": enc(ema), "rgb": list(rgb),
                        "source": source, "alarm": bool(alarm)})

    class FakeStop:
        def __init__(self):
            self._set = False

        def is_set(self):
            return self._set

        def set(self):
            self._set = True

    stop_evt = FakeStop()
    wait_plan = list(scen.get("wait_plan") or [])
    max_waits = int(scen["max_waits"])

    def wait_hook(seconds):
        waits.append(seconds)
        i = len(waits) - 1
        adv = wait_plan[i] if i < len(wait_plan) else float(seconds)
        clock.advance(adv)
        if len(waits) >= max_waits:
            stop_evt.set()

    with mock.patch.dict(sys.modules, {"hid": fake_hid}), patched_time(clock):
        a = aura_mb.AuraMainboard(log=logger.append)
        runner = aura_mb.MbTempRunner(
            a, lambda: cfg, read_temp, log=logger.append,
            on_sample=on_sample, water_alarm=water_alarm,
            clock=lambda: clock.monotonic(), wait=wait_hook)
        runner._stop_evt = stop_evt
        runner._run(stop_evt)
        a.close()
        state = aura_state(a)
    return {
        "ops": ops,
        "logger": list(logger),
        "samples": samples,
        "read_calls": read_calls,
        "alarm_calls": alarm_calls,
        "waits": waits,
        "sleeps": list(clock.sleeps),
        "clock": clock.monotonic(),
        "aura": state,
    }


def run_dl_scenario(scen):
    lookup = {}
    for e in scen["entries"]:
        lookup[(e["path"], e["name"])] = e["value"]
    calls = []
    raise_at = scen.get("raise_at")

    def read(path, name):
        idx = len(calls)
        calls.append([path, name])
        val = lookup.get((path, name))
        if raise_at is not None and raise_at == idx:
            msg = "lỗi đọc registry"
            if isinstance(val, dict) and val.get("t") == "raise":
                msg = val.get("msg", msg)
            raise OSError(msg)
        if not isinstance(val, dict):
            return None
        t = val.get("t")
        if t == "none":
            return None
        if t == "int":
            return int(val["v"])
        if t == "bool":
            return bool(val["v"])
        if t == "float":
            return float(val["v"])
        if t == "str":
            return str(val["v"])
        if t == "names":
            return list(val["v"])
        if t == "raise":
            raise OSError(val.get("msg", "lỗi đọc registry"))
        if t == "other":
            return {"unexpected": 1}
        raise ValueError(f"value type lạ: {t!r}")

    ok = aura_mb.windows_dynamic_lighting(read)
    return {"ok": bool(ok), "calls": calls}


# ===========================================================================
# main
# ===========================================================================
def build_all(seed=1):
    build_device_cases()
    build_runner_cases()
    build_dl_cases()
    rng = random.Random(seed)
    build_random_device_cases(rng)
    build_random_runner_cases(rng)
    build_random_dl_cases(rng)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    build_all(args.seed)
    counts = {}
    with open(args.out, "w", encoding="utf-8") as fh:
        for fn, cases, runner in (
            ("aura.device", DEVICE_SCENARIOS, run_device_scenario),
            ("aura.runner", RUNNER_SCENARIOS, run_runner_scenario),
            ("aura.dynamic_lighting", DL_SCENARIOS, run_dl_scenario),
        ):
            counts[fn] = len(cases)
            for scen in cases:
                out = runner(scen)
                rec = {"fn": fn, "args": [enc(scen)], "out": enc(out)}
                fh.write(json.dumps(rec, ensure_ascii=False,
                                    separators=(",", ":")) + "\n")
    total = sum(counts.values())
    print(f"{total} case, seed={args.seed}")
    for fn, n in counts.items():
        print(f"  {fn}: {n}")


if __name__ == "__main__":
    main()
