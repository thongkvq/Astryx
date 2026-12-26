#!/usr/bin/env python3
"""Ghi hanh vi lop `Screen` trong `turzx/device.py` (dong 168-402) cho parity.

Moi dong la mot kich ban: USB gia (`FakeBulkBus` phia Rust) + dong ho gia, roi goi
cac method cua `Screen`. Script chay duoc khi khong co pycryptodome: import
`tests/test_turzx_device.py` de cai shim DES qua openssl (giong record_dev.py).

Cung seed -> cung file JSONL tung byte: TZ=UTC0, gio co dinh, khong random,
thu tu dict Python co dinh. Anh duoc ma hoa bang PIL (turuong duong Rust image),
blob anh ghi ra `rust/target/parity-dev-turzx/<seed>/`; op chi giu 512 byte dau.
"""
from __future__ import annotations

import argparse
import json
import os
import struct
import sys
import time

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

import test_turzx_device as TD  # noqa: E402  (cai DES shim + fake USB)
from PIL import Image  # noqa: E402

from turzx import device as tdev  # noqa: E402

STAMP = 1_766_000_000.0
SYNC_FW = b"turzx_0001_0015"
SEED = 1
IMAGE_ROOT = "rust/target/parity-dev-turzx"

# Kich thuoc anh hop le cho show_landscape (ngang)
W, H = 1280, 720


def enc(v):
    if isinstance(v, bool):
        return v
    if isinstance(v, (bytes, bytearray, memoryview)):
        return {"$b": bytes(v).hex()}
    if isinstance(v, float):
        return v
    if isinstance(v, (list, tuple)):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        return {str(k): enc(x) for k, x in v.items()}
    if v is None or isinstance(v, (int, str)):
        return v
    raise TypeError(f"enc: {type(v)!r}")


# ===========================================================================
# USB gia
# ===========================================================================
class FakeUSBError(Exception):
    def __init__(self, message="usb error", errno=None):
        super().__init__(message)
        self.errno = errno


class CaseRecorder:
    """Ghi script USB da tieu thu + ops; dong thoi ghi blob anh ra file."""

    def __init__(self, scen, seed, out_root):
        self.scen = scen
        self.script = scen["script"]
        self.idx = 0
        self.ops = []
        self.image_idx = 0
        self.seed = seed
        self.out_root = out_root  # thu muc tuyet doi
        self.mismatch = None

    def _next(self, expected):
        if self.idx >= len(self.script):
            return None
        entry = self.script[self.idx]
        self.idx += 1
        if not isinstance(entry, dict) or entry.get("op") != expected:
            self.mismatch = (
                f"script mismatch case={self.scen['name']} idx={self.idx - 1} "
                f"expected={expected} got={entry!r}"
            )
            raise AssertionError(self.mismatch)
        return entry

    @staticmethod
    def _err_result(entry, op):
        kind = entry["err"]
        if kind == "timeout":
            return {"err": "timeout"}, FakeUSBError("Hết thời gian chờ thiết bị", errno=110)
        msg = entry.get("msg", "")
        errno = {"busy": 13, "gone": 5, "other": 5}[kind]
        return {"err": kind, "msg": msg}, FakeUSBError(msg, errno=errno)

    def _record_write(self, data, timeout, result):
        data = bytes(data)
        if len(data) > 512:
            body = TD.DES.new(tdev.KEY, 2, tdev.KEY).decrypt(data[:504])
            cmd = body[0]
            if cmd in (tdev.CMD_JPEG, tdev.CMD_PNG):
                ext = "jpg" if cmd == tdev.CMD_JPEG else "png"
                rel = f"{IMAGE_ROOT}/{self.seed}/{self.scen['name']}_{self.image_idx}.{ext}"
                self.image_idx += 1
                path = os.path.join(self.out_root, str(self.seed),
                                    f"{self.scen['name']}_{self.image_idx - 1}.{ext}")
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "wb") as fh:
                    fh.write(data[512:])
                self.ops.append({
                    "op": "write",
                    "image": {
                        "cmd": cmd,
                        "header": {"$b": data[:512].hex()},
                        "len": len(data) - 512,
                        "file": rel,
                    },
                    "timeout": timeout,
                    "result": result,
                })
                return
        self.ops.append({
            "op": "write",
            "data": {"$b": data.hex()},
            "timeout": timeout,
            "result": result,
        })

    def write(self, data, timeout):
        entry = self._next("write")
        if entry is None:
            result = {"ok": len(data)}
            n = len(data)
            self._record_write(data, timeout, result)
            return n
        if "err" in entry:
            result, exc = self._err_result(entry, "write")
            self._record_write(data, timeout, result)
            raise exc
        ok = entry.get("ok")
        if ok is True:
            n = len(data)
        elif isinstance(ok, dict):
            n = min(int(ok["n"]), len(data))
        else:
            raise AssertionError(f"write ok lạ: {ok!r}")
        result = {"ok": n}
        self._record_write(data, timeout, result)
        return n

    def read(self, size, timeout):
        entry = self._next("read")
        if entry is None:
            result = {"err": "timeout"}
            self.ops.append({
                "op": "read", "size": size, "timeout": timeout, "result": result,
            })
            raise FakeUSBError("Hết thời gian chờ thiết bị", errno=110)
        if "err" in entry:
            result, exc = self._err_result(entry, "read")
            self.ops.append({
                "op": "read", "size": size, "timeout": timeout, "result": result,
            })
            raise exc
        data = bytes.fromhex(entry["ok"]["$b"])
        self.ops.append({
            "op": "read",
            "size": size,
            "timeout": timeout,
            "result": {"bytes": {"$b": data.hex()}},
        })
        return data


class _FakeEndpoint:
    def __init__(self, recorder, address):
        self.rec = recorder
        self.bEndpointAddress = address

    def write(self, data, timeout=None):
        return self.rec.write(data, timeout)

    def read(self, size, timeout=None):
        return self.rec.read(size, timeout)


class _FakeInterface:
    def __init__(self, endpoints):
        self._endpoints = endpoints

    def __iter__(self):
        return iter(self._endpoints)


class _FakeConfig:
    def __init__(self, endpoints):
        self._interface = _FakeInterface(endpoints)

    def __getitem__(self, key):
        if key != (0, 0):
            raise KeyError(key)
        return self._interface


class _FakeDevice:
    def __init__(self, rec):
        self.rec = rec
        self.usb = rec.scen["usb"]
        self.configured = False
        self.disposed = False

    def set_configuration(self):
        mode = self.usb.get("set_configuration", "ok")
        if mode == "error":
            raise FakeUSBError(self.usb.get("set_configuration_msg", "fake config error"), errno=5)
        if mode == "busy":
            raise FakeUSBError(self.usb.get("set_configuration_msg", "fake config busy"), errno=13)
        self.configured = True

    def get_active_configuration(self):
        if self.usb.get("interfaces", "ok") == "error":
            raise FakeUSBError(self.usb.get("interfaces_msg", "fake interface error"), errno=5)
        eps = self.usb.get("endpoints")
        endpoints = []
        if eps:
            if eps.get("out") is not None:
                endpoints.append(_FakeEndpoint(self.rec, int(eps["out"])))
            if eps.get("in") is not None:
                endpoints.append(_FakeEndpoint(self.rec, int(eps["in"])))
        return _FakeConfig(endpoints)


class _Util:
    ENDPOINT_OUT = 0x00
    ENDPOINT_IN = 0x80

    def __init__(self, rec):
        self.rec = rec

    @staticmethod
    def endpoint_direction(address):
        return address & 0x80

    @staticmethod
    def dispose_resources(dev):
        dev.disposed = True


class _Core:
    USBError = FakeUSBError

    def __init__(self, rec):
        self.rec = rec
        self.dev = _FakeDevice(rec) if rec.scen["usb"]["find"] == "ok" else None

    def find(self, **kwargs):
        usb = self.rec.scen["usb"]
        mode = usb.get("find", "ok")
        if mode == "none":
            return None
        if mode == "busy":
            raise FakeUSBError(usb.get("find_msg", "fake busy"), errno=13)
        if mode == "error":
            raise FakeUSBError(usb.get("find_msg", "fake error"), errno=5)
        return self.dev


class FakeUSB:
    def __init__(self, rec):
        self.rec = rec
        self.core = _Core(rec)
        self.util = _Util(rec)


# ===========================================================================
# Kich ban: helper tao script entry
# ===========================================================================
def write_ops(write):
    """write: None/True = ok; int = ok n; tuple(kind, msg?) = loi."""
    if isinstance(write, tuple):
        kind = write[0]
        msg = write[1] if len(write) > 1 else None
        e = {"op": "write", "err": kind}
        if kind != "timeout" and msg is not None:
            e["msg"] = msg
        return [e]
    if write is None or write is True:
        return [{"op": "write", "ok": True}]
    return [{"op": "write", "ok": {"n": int(write)}}]


def read_op(reply):
    """reply: bytes = ok; None = timeout; tuple(kind, msg?) = loi."""
    if reply is None:
        return {"op": "read", "err": "timeout"}
    if isinstance(reply, (bytes, bytearray)):
        return {"op": "read", "ok": {"$b": bytes(reply).hex()}}
    kind = reply[0]
    msg = reply[1] if len(reply) > 1 else None
    e = {"op": "read", "err": kind}
    if kind != "timeout" and msg is not None:
        e["msg"] = msg
    return e


def exchange(reply, write=None, drains=(None,), do_drain=True, read_err=None):
    ops = write_ops(write)
    if isinstance(write, tuple):
        return ops
    if read_err is not None:
        ops.append(read_op(read_err))
        return ops
    ops.append(read_op(reply))
    if do_drain:
        for d in drains:
            ops.append(read_op(d))
    return ops


def cmd_reply(cmd, ok=True, length=512, chunk_size=None, depth=None, tail=b""):
    r = bytearray(length)
    if length > 0:
        r[0] = cmd & 0xFF
    if length > 1:
        r[1] = 200 if ok else 0
    if chunk_size is not None and length >= 12:
        r[8:12] = struct.pack(">I", chunk_size)
    if depth is not None and length > 8:
        r[8] = int(depth) & 0xFF
    if tail and length > 8:
        take = min(len(tail), length - 8)
        r[8:8 + take] = tail[:take]
    return bytes(r)


def sync_reply(cmd=10, ok=True, fw=SYNC_FW, length=512):
    return cmd_reply(cmd, ok=ok, length=length, tail=fw)


def open_attempt(reply, write=None, before=(None,), after=(None,), read_err=None):
    ops = []
    for b in before:
        ops.append(read_op(b))
    ops += exchange(reply, write=write, drains=after, read_err=read_err)
    return ops


def open_script():
    return open_attempt(sync_reply())


OMIT = object()


def stream_script(chunk_size=tdev.DEFAULT_CHUNK_SIZE, brightness=OMIT, reject=None,
                  write_short=None, write_err=None, read_err=None, chunk_reply=None):
    """Script cho start_stream (moi lenh drain=True, rieng anh 102 la write lon)."""
    steps = [(123, "cmd"), (111, "cmd"), (112, "cmd"), (13, "cmd")]
    if brightness is not OMIT:
        steps.append((14, "brightness"))
    steps += [(41, "cmd"), (102, "image"), (15, "cmd"), (17, "chunk")]
    ops = []
    for cmd, kind in steps:
        if reject == cmd:
            ops += exchange(cmd_reply(cmd, ok=False), drains=(None,))
            break
        write = None
        if write_short == cmd:
            write = 10
        if write_err is not None and write_err[0] == cmd:
            write = (write_err[1], write_err[2])
        if kind == "chunk":
            reply = chunk_reply if chunk_reply is not None else cmd_reply(17, True, chunk_size=chunk_size)
        else:
            reply = cmd_reply(cmd, True)
        if read_err is not None and read_err[0] == cmd:
            ops += exchange(b"", write=write, read_err=(read_err[1], read_err[2]))
            break
        ops += exchange(reply, write=write, drains=(None,))
        if isinstance(write, tuple):
            break
    return ops


def status_ops(replies, write=None, read_err=None):
    ops = write_ops(write)
    if isinstance(write, tuple):
        return ops
    if read_err is not None:
        ops.append(read_op(read_err))
        return ops
    for r in replies:
        ops.append(read_op(r))
    return ops


def feed_ops(replies121, depth=0, write121=None, write122=None, replies122=None,
             include_status=True, read_err121=None):
    ops = write_ops(write121)
    if isinstance(write121, tuple):
        return ops
    if read_err121 is not None:
        ops.append(read_op(read_err121))
        return ops
    for r in replies121:
        ops.append(read_op(r))
    if include_status:
        ops += write_ops(write122)
        if isinstance(write122, tuple):
            return ops
        if replies122 is None:
            replies122 = [cmd_reply(122, True, depth=depth)]
        for r in replies122:
            ops.append(read_op(r))
    return ops


# ===========================================================================
# Kich ban: helper scenario / call / image
# ===========================================================================
def make_usb(find="ok", find_msg=None, find_errno=None, set_configuration="ok",
             set_configuration_msg=None, interfaces="ok", interfaces_msg=None,
             endpoints=None):
    usb = {"find": find}
    if find in ("busy", "error"):
        usb["find_msg"] = find_msg if find_msg is not None else (
            "fake busy" if find == "busy" else "fake error"
        )
        usb["find_errno"] = 13 if find == "busy" else 5
        if find_errno is not None:
            usb["find_errno"] = find_errno
    usb["set_configuration"] = set_configuration
    if set_configuration in ("error", "busy"):
        usb["set_configuration_msg"] = (
            set_configuration_msg if set_configuration_msg is not None
            else ("fake config busy" if set_configuration == "busy" else "fake config error")
        )
    usb["interfaces"] = interfaces
    if interfaces == "error":
        usb["interfaces_msg"] = interfaces_msg if interfaces_msg is not None else "fake interface error"
    usb["endpoints"] = {"out": 2, "in": 129} if endpoints is None else endpoints
    return usb


def C_open():
    return {"m": "open"}


def C_brightness(level):
    return {"m": "brightness", "level": level}


def C_show(fmt, quality, image):
    return {"m": "show_landscape", "fmt": fmt, "quality": quality, "image": image}


def C_start(fps=25, brightness=OMIT):
    c = {"m": "start_stream", "fps": fps}
    if brightness is not OMIT:
        c["brightness"] = brightness
    return c


def C_feed(chunk, last=False):
    if isinstance(chunk, (bytes, bytearray)):
        chunk = {"$b": bytes(chunk).hex()}
    return {"m": "feed", "chunk": chunk, "last": last}


def C_status():
    return {"m": "stream_status"}


def C_clear():
    return {"m": "clear_overlay"}


def C_stop():
    return {"m": "stop_stream"}


def C_close():
    return {"m": "close"}


def img(w, h, pattern="gradient", seed=0, alpha=255, rgba=None):
    spec = {"w": w, "h": h, "pattern": pattern, "seed": seed, "alpha": alpha}
    if pattern == "solid":
        spec["rgba"] = list(rgba if rgba is not None else [10, 20, 30, alpha])
    return spec


SCENARIOS: list[dict] = []
NAMES: set[str] = set()


def add_case(name, calls, script, usb=None, now=STAMP):
    if name in NAMES:
        raise AssertionError(f"trung ten case: {name}")
    NAMES.add(name)
    SCENARIOS.append({
        "name": name,
        "now": now,
        "tz_offset": 0,
        "usb": make_usb() if usb is None else usb,
        "script": script,
        "calls": calls,
    })


# ===========================================================================
# Mo phong 1 case
# ===========================================================================
def make_image(spec):
    w, h = int(spec["w"]), int(spec["h"])
    pattern = spec.get("pattern", "gradient")
    seed = int(spec.get("seed", 0))
    alpha = int(spec.get("alpha", 255)) & 0xFF
    if pattern == "solid":
        rgba = spec.get("rgba")
        if rgba is None:
            rgba = [0, 0, 0, alpha]
        return Image.new("RGBA", (w, h), tuple(int(x) & 0xFF for x in rgba))
    buf = bytearray(w * h * 4)
    i = 0
    if pattern == "gradient":
        for y in range(h):
            for x in range(w):
                buf[i] = (x * 3 + y * 5 + seed) & 0xFF
                buf[i + 1] = (x * 7 + y * 11 + seed * 3) & 0xFF
                buf[i + 2] = (x * 13 + y * 17 + seed * 5) & 0xFF
                buf[i + 3] = alpha
                i += 4
    elif pattern == "noise":
        state = seed & 0xFFFFFFFF
        for _y in range(h):
            for _x in range(w):
                state = (state * 1664525 + 1013904223) & 0xFFFFFFFF
                buf[i] = (state >> 24) & 0xFF
                buf[i + 1] = (state >> 16) & 0xFF
                buf[i + 2] = (state >> 8) & 0xFF
                buf[i + 3] = alpha
                i += 4
    else:
        raise ValueError(f"pattern lạ: {pattern!r}")
    return Image.frombuffer("RGBA", (w, h), bytes(buf), "raw", "RGBA", 0, 1)


def decode_chunk(chunk):
    if "$b" in chunk:
        return bytes.fromhex(chunk["$b"])
    n = int(chunk["len"])
    byte = int(chunk["byte"]) & 0xFF
    return bytes([byte]) * n


def run_case(scen):
    rec = CaseRecorder(scen, SEED, os.path.join(ROOT, IMAGE_ROOT))
    usb = FakeUSB(rec)
    now = float(scen["now"])
    screen = tdev.Screen(usb_module=usb, clock=lambda: now)
    results = []
    for call in scen["calls"]:
        m = call["m"]
        try:
            if m == "open":
                v = screen.open()
            elif m == "brightness":
                v = screen.brightness(call["level"])
            elif m == "show_landscape":
                im = make_image(call["image"])
                v = screen.show_landscape(
                    im, fmt=call.get("fmt", "jpeg"), quality=call.get("quality", 90)
                )
            elif m == "start_stream":
                kw = {"fps": call.get("fps", tdev.STREAM_FPS)}
                if "brightness" in call:
                    kw["brightness"] = call["brightness"]
                v = screen.start_stream(**kw)
            elif m == "feed":
                chunk = decode_chunk(call["chunk"])
                v = screen.feed(chunk, last=bool(call.get("last", False)))
            elif m == "stream_status":
                v = screen.stream_status()
            elif m == "clear_overlay":
                v = screen.clear_overlay()
            elif m == "stop_stream":
                v = screen.stop_stream()
            elif m == "close":
                v = screen.close()
            else:
                raise AssertionError(f"method lạ: {m!r}")
            results.append({"m": m, "ok": enc(v)})
        except Exception as exc:  # noqa: BLE001 - ghi dung ten lop loi Python
            results.append({"m": m, "err": type(exc).__name__, "msg": str(exc)})
    if rec.mismatch is not None:
        raise AssertionError(rec.mismatch)
    return {"ops": rec.ops, "results": results}


# ===========================================================================
# Sinh kich ban
# ===========================================================================
GOOD = sync_reply()
JUNK = b"\xde\xad\xbe\xef" + b"\x00" * 16
SYNC_STALE_CMD = sync_reply(cmd=14, ok=True)
SYNC_BADACK = sync_reply(cmd=10, ok=False)
SYNC_SHORT1 = bytes([10])


def build_open_cases():
    # --- open thanh cong / sync
    add_case("open_ok", [C_open()], open_script())

    # byte0 sai (reply cu) 1, 2 lan roi dung
    one = open_attempt(sync_reply(cmd=0)) + open_attempt(GOOD)
    add_case("open_sync_badcmd_once_then_ok", [C_open()], one)
    two = (open_attempt(sync_reply(cmd=0)) + open_attempt(sync_reply(cmd=0))
           + open_attempt(GOOD))
    add_case("open_sync_badcmd_twice_then_ok", [C_open()], two)
    three = (open_attempt(sync_reply(cmd=0)) + open_attempt(sync_reply(cmd=0))
             + open_attempt(sync_reply(cmd=0)))
    # Python chi kiem tra reply[1] == 0xC8 sau vong 3 lan; byte0 sai nhung ack dung
    # van duoc chap nhan (firmware lay tu byte 8 cua reply cuoi).
    add_case("open_sync_badcmd_three_times_ack_ok_succeeds", [C_open()], three)
    three_lost = (open_attempt(sync_reply(cmd=0, ok=False))
                  + open_attempt(sync_reply(cmd=0, ok=False))
                  + open_attempt(sync_reply(cmd=0, ok=False)))
    add_case("open_sync_badcmd_three_times_lost", [C_open()], three_lost)

    # reply cu con sot lai (cmd 14) roi sync that
    add_case("open_sync_stale_cmd_then_ok", [C_open()],
             open_attempt(SYNC_STALE_CMD) + open_attempt(GOOD))
    # byte1 != 0xC8
    add_case("open_sync_bad_ack", [C_open()], open_attempt(SYNC_BADACK))
    # reply ngan / rong
    add_case("open_sync_reply_one_byte", [C_open()], open_attempt(SYNC_SHORT1))
    # reply rong: byte0 khong phai 10 -> thu lai 3 lan
    empty = (open_attempt(b"") + open_attempt(b"") + open_attempt(b""))
    add_case("open_sync_reply_empty_three_tries", [C_open()], empty)
    # firmware co NUL / byte >= 0x80
    add_case("open_firmware_nul", [C_open()],
             open_attempt(sync_reply(fw=b"turzx\x00junk")))
    add_case("open_firmware_high_bytes", [C_open()],
             open_attempt(sync_reply(fw=b"\xff\x80abc")))
    add_case("open_firmware_spaces", [C_open()],
             open_attempt(sync_reply(fw=b"  turzx_9  ")))
    # drain doc du lieu sot truoc sync
    add_case("open_drain_stale_data", [C_open()],
             open_attempt(GOOD, before=(JUNK, JUNK, None)))
    # find none / busy / error
    add_case("open_find_none", [C_open()], [],
             usb=make_usb(find="none"))
    add_case("open_find_busy", [C_open()], [],
             usb=make_usb(find="busy", find_msg="fake busy"))
    add_case("open_find_error", [C_open()], [],
             usb=make_usb(find="error", find_msg="fake error"))
    # set_configuration error (khong busy -> bo qua), busy -> DeviceBusy
    add_case("open_set_config_error_ignored", [C_open()], open_script(),
             usb=make_usb(set_configuration="error",
                          set_configuration_msg="fake config error"))
    add_case("open_set_config_busy", [C_open()], [],
             usb=make_usb(set_configuration="busy",
                          set_configuration_msg="fake config busy"))
    # interfaces error
    add_case("open_interfaces_error", [C_open()], [],
             usb=make_usb(interfaces="error",
                          interfaces_msg="fake interface error"))
    # thieu endpoint
    add_case("open_endpoints_missing_both", [C_open()], [],
             usb=make_usb(endpoints=None))
    add_case("open_endpoints_missing_out", [C_open()], [],
             usb=make_usb(endpoints={"out": None, "in": 129}))
    add_case("open_endpoints_missing_in", [C_open()], [],
             usb=make_usb(endpoints={"out": 2, "in": None}))
    add_case("open_endpoints_empty_obj", [C_open()], [],
             usb=make_usb(endpoints={}))
    # endpoint read/write timeout, gone, busy, other
    add_case("open_sync_write_timeout", [C_open()],
             open_attempt(b"", write=("timeout",)), usb=make_usb())
    add_case("open_sync_write_busy", [C_open()],
             open_attempt(b"", write=("busy", "fake busy")), usb=make_usb())
    add_case("open_sync_write_gone", [C_open()],
             open_attempt(b"", write=("gone", "fake gone")), usb=make_usb())
    add_case("open_sync_write_other", [C_open()],
             open_attempt(b"", write=("other", "fake other")), usb=make_usb())
    add_case("open_sync_read_timeout", [C_open()],
             open_attempt(b"", read_err=("timeout",)))
    add_case("open_sync_read_busy", [C_open()],
             open_attempt(b"", read_err=("busy", "fake busy")))
    add_case("open_sync_read_gone", [C_open()],
             open_attempt(b"", read_err=("gone", "fake gone")))
    add_case("open_sync_read_other", [C_open()],
             open_attempt(b"", read_err=("other", "fake other")))
    # drain doc bi loi USB (bi nuot) roi sync thanh cong
    add_case("open_drain_error_then_ok", [C_open()],
             open_attempt(GOOD, before=(("busy", "fake busy"),)))
    # write ngan byte (n=10) o sync van tiep tuc
    add_case("open_sync_write_short", [C_open()], open_attempt(GOOD, write=10))
    # gio khac
    add_case("open_ok_other_time", [C_open()], open_script(), now=1766000123.456)


def build_brightness_cases():
    for lv in (0, 1, 50, 60, 99, 100, 101, -1, 250):
        add_case(f"brightness_{str(lv).replace('-', 'neg')}",
                 [C_open(), C_brightness(lv)],
                 open_script() + exchange(cmd_reply(14)))
    # write ngan / loi USB / read loi
    add_case("brightness_write_short", [C_open(), C_brightness(60)],
             open_script() + exchange(cmd_reply(14), write=10))
    add_case("brightness_write_timeout", [C_open(), C_brightness(60)],
             open_script() + exchange(b"", write=("timeout",)))
    add_case("brightness_write_gone", [C_open(), C_brightness(60)],
             open_script() + exchange(b"", write=("gone", "fake gone")))
    add_case("brightness_write_busy", [C_open(), C_brightness(60)],
             open_script() + exchange(b"", write=("busy", "fake busy")))
    add_case("brightness_read_timeout", [C_open(), C_brightness(60)],
             open_script() + exchange(b"", read_err=("timeout",)))
    add_case("brightness_read_gone", [C_open(), C_brightness(60)],
             open_script() + exchange(b"", read_err=("gone", "fake gone")))
    # drain sau lenh co doc du lieu sot
    add_case("brightness_drain_stale_data", [C_open(), C_brightness(50)],
             open_script() + exchange(cmd_reply(14), drains=(JUNK, None)))
    # now khac
    add_case("brightness_60_other_time", [C_open(), C_brightness(60)],
             open_script() + exchange(cmd_reply(14)), now=1766086400.75)


def build_show_cases():
    g = img(W, H, "gradient", seed=3, alpha=255)
    g2 = img(W, H, "gradient", seed=11, alpha=200)
    png = img(W, H, "gradient", seed=5, alpha=255)
    solid = img(W, H, "solid", seed=0, alpha=255, rgba=[10, 20, 30, 255])
    noise = img(W, H, "noise", seed=7, alpha=255)

    add_case("show_jpeg_default", [C_open(), C_show("jpeg", 90, g)],
             open_script() + exchange(cmd_reply(101)))
    add_case("show_jpeg_quality50", [C_open(), C_show("jpeg", 50, g2)],
             open_script() + exchange(cmd_reply(101)))
    add_case("show_jpeg_quality100", [C_open(), C_show("jpeg", 100, g2)],
             open_script() + exchange(cmd_reply(101)))
    add_case("show_png_gradient", [C_open(), C_show("png", 90, png)],
             open_script() + exchange(cmd_reply(102)))
    add_case("show_png_noise_too_big_fallback_jpeg",
             [C_open(), C_show("png", 90, noise)],
             open_script() + exchange(cmd_reply(101)))
    add_case("show_solid_jpeg_small", [C_open(), C_show("jpeg", 90, solid)],
             open_script() + exchange(cmd_reply(101)))
    add_case("show_solid_png_small", [C_open(), C_show("png", 90, solid)],
             open_script() + exchange(cmd_reply(102)))
    # fmt la
    add_case("show_fmt_gif_valueerror", [C_open(), C_show("gif", 90, g)],
             open_script())
    add_case("show_fmt_space_gif_valueerror", [C_open(), C_show(" Gif ", 90, g)],
             open_script())
    # sai kich thuoc
    add_case("show_size_portrait_valueerror",
             [C_open(), C_show("jpeg", 90, img(720, 1280, "gradient", seed=1))],
             open_script())
    add_case("show_size_100x100_valueerror",
             [C_open(), C_show("jpeg", 90, img(100, 100, "gradient", seed=1))],
             open_script())
    # write ngan / read loi (van nhan dien anh + luu blob)
    # Luu y: harness Rust hien tai (turzx_parity.rs validate_image_write) khong chap
    # nhan image op co result loi, nen khong tao case write-timeout/gone cho anh.
    add_case("show_jpeg_write_short", [C_open(), C_show("jpeg", 90, solid)],
             open_script() + exchange(cmd_reply(101), write=10))
    add_case("show_jpeg_read_timeout", [C_open(), C_show("jpeg", 90, solid)],
             open_script() + exchange(b"", read_err=("timeout",)))
    add_case("show_png_write_short", [C_open(), C_show("png", 90, solid)],
             open_script() + exchange(cmd_reply(102), write=10))


def build_start_stream_cases():
    # day du thu tu, khong brightness
    add_case("start_stream_ok_no_brightness", [C_open(), C_start()],
             open_script() + stream_script())
    # co brightness
    add_case("start_stream_ok_brightness60", [C_open(), C_start(brightness=60)],
             open_script() + stream_script(brightness=60))
    add_case("start_stream_ok_brightness_250", [C_open(), C_start(brightness=250)],
             open_script() + stream_script(brightness=250))
    # chunk size tra ve
    add_case("start_stream_chunk_zero_default", [C_open(), C_start()],
             open_script() + stream_script(chunk_size=0))
    add_case("start_stream_chunk_gt_max_default", [C_open(), C_start()],
             open_script() + stream_script(chunk_size=tdev.MAX_CHUNK_SIZE + 1))
    add_case("start_stream_chunk_min_1", [C_open(), C_start()],
             open_script() + stream_script(chunk_size=1))
    add_case("start_stream_chunk_max", [C_open(), C_start()],
             open_script() + stream_script(chunk_size=tdev.MAX_CHUNK_SIZE))
    add_case("start_stream_chunk_mid_700000", [C_open(), C_start()],
             open_script() + stream_script(chunk_size=700000))
    # reply 17 ngan < 12 byte -> 202752
    add_case("start_stream_17_reply_len11",
             [C_open(), C_start()],
             open_script() + stream_script(chunk_reply=cmd_reply(17, True, length=11)))
    add_case("start_stream_17_reply_len8",
             [C_open(), C_start()],
             open_script() + stream_script(chunk_reply=cmd_reply(17, True, length=8)))
    # tung lenh setup bi tu choi (byte1 != 0xC8) -> DeviceLost
    for cmd in (123, 111, 112, 13, 41, 15, 17):
        add_case(f"start_stream_reject_{cmd}", [C_open(), C_start()],
                 open_script() + stream_script(reject=cmd))
    # fps clamp
    add_case("start_stream_fps_0_clamp", [C_open(), C_start(fps=0)],
             open_script() + stream_script())
    add_case("start_stream_fps_999_clamp", [C_open(), C_start(fps=999)],
             open_script() + stream_script())
    # write ngan o cac buoc setup
    add_case("start_stream_123_write_short", [C_open(), C_start()],
             open_script() + stream_script(write_short=123))
    add_case("start_stream_111_write_short", [C_open(), C_start()],
             open_script() + stream_script(write_short=111))
    add_case("start_stream_image_write_short", [C_open(), C_start()],
             open_script() + stream_script(write_short=102))
    # USB loi giua chung
    add_case("start_stream_111_read_timeout", [C_open(), C_start()],
             open_script() + stream_script(read_err=(111, "timeout", None)))
    add_case("start_stream_111_read_gone", [C_open(), C_start()],
             open_script() + stream_script(read_err=(111, "gone", "fake gone")))
    add_case("start_stream_123_write_gone", [C_open(), C_start()],
             open_script() + stream_script(write_err=(123, "gone", "fake gone")))
    add_case("start_stream_13_write_busy", [C_open(), C_start()],
             open_script() + stream_script(write_err=(13, "busy", "fake busy")))
    add_case("start_stream_image_read_timeout", [C_open(), C_start()],
             open_script() + stream_script(read_err=(102, "timeout", None)))
    add_case("start_stream_17_read_timeout", [C_open(), C_start()],
             open_script() + stream_script(read_err=(17, "timeout", None)))


START = stream_script()


def build_feed_cases():
    chunk = b"\x00\x00\x00\x00hello-stream"
    # feed after start_stream, last false/true, depth khac
    add_case("feed_after_start_last_false",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=2))
    add_case("feed_after_start_last_true",
             [C_open(), C_start(), C_feed(chunk, True)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=1))
    add_case("feed_chunk_empty_last_false",
             [C_open(), C_start(), C_feed(b"", False)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=0))
    add_case("feed_chunk_empty_last_true",
             [C_open(), C_start(), C_feed(b"", True)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=0))
    add_case("feed_queue_depth_zero",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=0))
    add_case("feed_queue_depth_255",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START + feed_ops([cmd_reply(121)], depth=255))
    # chunk qua MAX -> ValueError, khong co op USB nao (chua open)
    add_case("feed_chunk_too_big_no_usb_ops",
             [C_feed({"len": 1048577, "byte": 0}, False)], [])
    # chunk dung MAX (1 MiB) sau open+start? file JSONL se rat to; chi test ValueError
    # phan hoi cu sot lai o 121
    stale = cmd_reply(0, True)
    add_case("feed_121_stale_once_then_ok",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START + feed_ops([stale, cmd_reply(121)], depth=3))
    # stale nhieu lan nhung con trong gioi han (5 lan)
    add_case("feed_121_stale_five_then_ok",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([stale] * 5 + [cmd_reply(121)], depth=4))
    # vuot gioi han retry (11 lan doc deu lech) -> feed van goi 122
    add_case("feed_121_stale_loop_exhausted_still_ok",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([stale] * 11, depth=5))
    # phan hoi cu o 122
    add_case("feed_122_stale_once_then_ok",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], depth=6,
                        replies122=[stale, cmd_reply(122, True, depth=6)]))
    add_case("feed_122_stale_loop_exhausted_returns_last",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], include_status=False)
             + status_ops([cmd_reply(121, True, depth=7)] * 11))
    # read timeout o 121 / 122
    add_case("feed_121_read_timeout",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([], include_status=False, read_err121=("timeout",)))
    add_case("feed_122_read_timeout",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], include_status=True,
                        replies122=[("timeout",)]))
    # read loi USB khac o 121/122
    add_case("feed_121_read_gone",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([], include_status=False,
                        read_err121=("gone", "fake gone")))
    add_case("feed_122_read_busy",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], include_status=True,
                        replies122=[("busy", "fake busy")]))
    # stale loop gap USB timeout giua chung
    add_case("feed_121_stale_then_read_timeout",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([stale, stale, ("timeout",)],
                        include_status=False))
    # write ngan / write loi
    add_case("feed_121_write_short",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], depth=2, write121=10))
    add_case("feed_122_write_short",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([cmd_reply(121)], depth=2, write122=10))
    add_case("feed_121_write_gone",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([], include_status=False,
                        write121=("gone", "fake gone")))
    add_case("feed_121_write_timeout",
             [C_open(), C_start(), C_feed(chunk, False)],
             open_script() + START
             + feed_ops([], include_status=False, write121=("timeout",)))
    add_case("feed_122_write_busy",
             [C_open(), C_start(), C_feed(chunk, True)],
             open_script() + START
             + feed_ops([cmd_reply(121)], include_status=True,
                        write122=("busy", "fake busy")))


def build_status_cases():
    add_case("stream_status_depth_3",
             [C_open(), C_start(), C_status()],
             open_script() + START + status_ops([cmd_reply(122, True, depth=3)]))
    add_case("stream_status_depth_0",
             [C_open(), C_start(), C_status()],
             open_script() + START + status_ops([cmd_reply(122, True, depth=0)]))
    add_case("stream_status_reply_short_len8",
             [C_open(), C_start(), C_status()],
             open_script() + START
             + status_ops([cmd_reply(122, True, length=8)]))
    add_case("stream_status_usb_error",
             [C_open(), C_start(), C_status()],
             open_script() + START
             + status_ops([], read_err=("timeout",)))
    add_case("stream_status_write_gone",
             [C_open(), C_start(), C_status()],
             open_script() + START
             + status_ops([], write=("gone", "fake gone")))
    add_case("stream_status_stale_122_once",
             [C_open(), C_start(), C_status()],
             open_script() + START
             + status_ops([cmd_reply(121, True, depth=1),
                           cmd_reply(122, True, depth=5)]))
    add_case("stream_status_stale_122_loop_exhausted",
             [C_open(), C_start(), C_status()],
             open_script() + START
             + status_ops([cmd_reply(121, True, depth=7)] * 11))


def build_clear_overlay_cases():
    add_case("clear_overlay_ok", [C_open(), C_clear()],
             open_script()
             + exchange(cmd_reply(123))
             + exchange(cmd_reply(102)))
    add_case("clear_overlay_123_write_gone", [C_open(), C_clear()],
             open_script() + exchange(b"", write=("gone", "fake gone")))
    add_case("clear_overlay_102_read_timeout", [C_open(), C_clear()],
             open_script()
             + exchange(cmd_reply(123))
             + exchange(b"", read_err=("timeout",)))
    add_case("clear_overlay_102_write_short", [C_open(), C_clear()],
             open_script()
             + exchange(cmd_reply(123))
             + exchange(cmd_reply(102), write=10))


def build_stop_close_cases():
    add_case("stop_stream_without_open", [C_stop()], [])
    add_case("stop_stream_after_open", [C_open(), C_stop()],
             open_script() + exchange(cmd_reply(123)))
    add_case("stop_stream_error_swallowed_then_close", [C_open(), C_start(), C_stop(), C_close()],
             open_script() + START + exchange(b"", read_err=("timeout",)))
    add_case("stop_stream_write_gone_swallowed_then_close",
             [C_open(), C_start(), C_stop(), C_close()],
             open_script() + START + exchange(b"", write=("gone", "fake gone")))
    add_case("stop_stream_then_close_no_extra_123",
             [C_open(), C_start(), C_stop(), C_close()],
             open_script() + START + exchange(cmd_reply(123)))
    add_case("close_without_open", [C_close()], [])
    add_case("close_after_open_no_stream", [C_open(), C_close()],
             open_script())
    add_case("close_twice", [C_open(), C_close(), C_close()],
             open_script())
    add_case("close_streaming_sends_123", [C_open(), C_start(), C_close()],
             open_script() + START + exchange(cmd_reply(123)))
    add_case("close_streaming_123_write_timeout", [C_open(), C_start(), C_close()],
             open_script() + START + exchange(b"", write=("timeout",)))
    add_case("close_streaming_123_write_gone", [C_open(), C_start(), C_close()],
             open_script() + START + exchange(b"", write=("gone", "fake gone")))
    add_case("close_streaming_123_write_short", [C_open(), C_start(), C_close()],
             open_script() + START + exchange(cmd_reply(123), write=10))
    add_case("close_streaming_123_read_timeout", [C_open(), C_start(), C_close()],
             open_script() + START + exchange(b"", read_err=("timeout",)))


def build_not_open_cases():
    add_case("brightness_without_open", [C_brightness(50)], [])
    add_case("feed_without_open", [C_feed(b"abc", False)], [])
    add_case("stream_status_without_open", [C_status()], [])
    add_case("start_stream_without_open", [C_start()], [])
    add_case("clear_overlay_without_open", [C_clear()], [])
    add_case("show_landscape_without_open",
             [C_show("jpeg", 90, img(W, H, "solid", alpha=255, rgba=[1, 2, 3, 255]))],
             [])
    add_case("feed_too_big_without_open",
             [C_feed({"len": 1048577, "byte": 0}, True)], [])


def build_all():
    build_open_cases()
    build_brightness_cases()
    build_show_cases()
    build_start_stream_cases()
    build_feed_cases()
    build_status_cases()
    build_clear_overlay_cases()
    build_stop_close_cases()
    build_not_open_cases()


def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    build_all()
    with open(args.out, "w", encoding="utf-8") as fh:
        for scen in SCENARIOS:
            out = run_case(scen)
            rec = {"fn": "turzx.screen", "args": [enc(scen)], "out": enc(out)}
            fh.write(json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(SCENARIOS)} case, seed={SEED}")
    for name in sorted(NAMES):
        print(f"  {name}")


if __name__ == "__main__":
    main()
