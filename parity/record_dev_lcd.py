#!/usr/bin/env python3
"""Ghi hanh vi man LCD 5" tren main (`rog_lcd.py`) cho parity Rust.

Moi dong JSONL la mot kich ban:
- `lcd.device`: lop `LcdDevice` that voi `hid`/`usb` gia + dong ho gia.
- `lcd.live`: `LiveRunner` that (SensorHub gia, dong ho gia, Event gia).
- `lcd.slideshow`: `SlideshowRunner` that.
- `lcd.prepare_image`: `prepare_image` voi anh nguon sinh tu seed.
- `lcd.encode_jpeg`: `encode_jpeg` + metadata DQT/SOF0/SOS.
- `lcd.patch_component_ids`: `patch_jfif_component_ids` tren du lieu thu.

Cung seed -> cung file JSONL tung byte (TZ=UTC0, gio co dinh, khong random
ngoai `random.Random(seed)`). Anh/media ghi ra `rust/target/parity-dev-lcd/<seed>/`.
"""
from __future__ import annotations

import argparse
import json
import math
import os
import random
import sys
import time
import types

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

from PIL import Image  # noqa: E402

import rog_lcd as RL  # noqa: E402

MEDIA_ROOT = "rust/target/parity-dev-lcd"
SEED = 1
NOW = 1_766_000_000.0
LINES: list[tuple[str, dict, dict]] = []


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


def media_dir():
    d = os.path.join(ROOT, MEDIA_ROOT, str(SEED))
    os.makedirs(d, exist_ok=True)
    return d


def media_rel(name: str) -> str:
    return f"{MEDIA_ROOT}/{SEED}/{name}"


def media_abs(name: str) -> str:
    return os.path.join(ROOT, MEDIA_ROOT, str(SEED), name)


# --------------------------------------------------------------------------- #
# Dong ho gia
# --------------------------------------------------------------------------- #
class FakeTime:
    def __init__(self):
        self.mono = 0.0
        self.wall = NOW
        self.sleeps: list[float] = []

    def monotonic(self):
        return self.mono

    def time(self):
        return self.wall

    def sleep(self, d):
        d = float(d)
        self.sleeps.append(d)
        self.mono += d
        self.wall += d


# --------------------------------------------------------------------------- #
# hid / usb gia
# --------------------------------------------------------------------------- #
def op_err(entry):
    kind = entry["err"]
    if kind == "timeout":
        return {"err": "timeout"}
    return {"err": kind, "msg": entry.get("msg", "")}


def err_message(entry):
    if entry["err"] == "timeout":
        return "Hết thời gian chờ thiết bị"
    return entry.get("msg", "")


class USBError(Exception):
    pass


class Rec:
    def __init__(self, scenario, clock: FakeTime):
        self.clock = clock
        self.logs: list[str] = []
        self.hid_ops: list[dict] = []
        self.bulk_ops: list[dict] = []
        self.hid_specs = scenario.get("hid", {}).get("devices", [])
        self.bulk_spec = scenario.get("bulk", {})
        self.hid_scripts: dict[str, list] = {}
        self.bulk_script = list(self.bulk_spec.get("script", []))
        self.bulk_script_pos = 0
        self.hid_handle = None
        self.usb_dev = None
        self.bulk_declared_open = None


class FakeHidHandle:
    def __init__(self, rec: Rec):
        self.rec = rec
        self.spec = None
        self.opened = False
        self.script = []
        self.pos = 0

    def open_path(self, path):
        rec = self.rec
        target = "hid:" + str(path)
        spec = next((d for d in rec.hid_specs if d["path"] == path), None)
        if spec is None:
            msg = f"không thấy thiết bị HID {path}"
            rec.hid_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                                "result": {"err": "not_found", "msg": msg}})
            raise OSError(msg)
        if spec.get("open_err"):
            e = spec["open_err"]
            res = op_err(e)
            rec.hid_ops.append({"op": "open", "target": target, "kind": "mb-lcd", "result": res})
            raise OSError(err_message(e))
        rec.hid_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                            "result": {"ok": True}})
        self.spec = spec
        self.script = spec.get("script", [])
        self.pos = 0
        self.opened = True

    def _expand_burst(self, entry, read_timeout):
        # entry {"op":"read","burst_ms":T}: mo thanh ca chuoi lan doc rong cho
        # den khi het han T (giong vong `while mono < end` cua `_wait`).
        burst = float(entry["burst_ms"])
        per = float(read_timeout) / 1000.0
        m = self.rec.clock.mono
        end = m + burst / 1000.0
        n = 0
        while m < end:
            m += per
            n += 1
        repl = [{"op": "read", "err": "timeout", "msg": ""} for _ in range(max(1, n))]
        self.script[self.pos:self.pos + 1] = repl
        return len(repl)

    def _next(self, op, read_timeout=None):
        while self.pos < len(self.script):
            entry = self.script[self.pos]
            if op == "read" and isinstance(entry, dict) and "burst_ms" in entry:
                n = self._expand_burst(entry, read_timeout or 50)
                if n <= 0:
                    self.pos += 1
                    continue
                continue
            self.pos += 1
            if entry.get("op") != op:
                raise AssertionError(f"script hid lech: mong {op}, gap {entry!r}")
            return entry
        return None

    def write(self, data):
        rec = self.rec
        data = bytes(data)
        target = "hid:" + str(self.spec["path"])
        entry = self._next("write")
        if entry is None:
            n = len(data)
            result = {"ok": n}
        elif "err" in entry:
            result = op_err(entry)
            rec.hid_ops.append({"op": "write", "target": target, "data": {"$b": data.hex()},
                                "timeout": 0, "result": result})
            raise OSError(err_message(entry))
        else:
            ok = entry["ok"]
            if ok is True:
                n = len(data)
            else:
                n = min(int(ok["n"]), len(data))
            result = {"ok": n}
        rec.hid_ops.append({"op": "write", "target": target, "data": {"$b": data.hex()},
                            "timeout": 0, "result": result})
        return n

    def read(self, size, timeout):
        rec = self.rec
        target = "hid:" + str(self.spec["path"])
        entry = self._next("read", timeout)
        if entry is None:
            rec.hid_ops.append({"op": "read", "target": target, "size": size, "timeout": timeout,
                                "result": {"bytes": {"$b": ""}}})
            rec.clock.sleep(timeout / 1000.0)
            return b""
        if "err" in entry:
            if entry["err"] == "timeout":
                rec.hid_ops.append({"op": "read", "target": target, "size": size,
                                    "timeout": timeout, "result": {"bytes": {"$b": ""}}})
                rec.clock.sleep(timeout / 1000.0)
                return b""
            result = op_err(entry)
            rec.hid_ops.append({"op": "read", "target": target, "size": size,
                                "timeout": timeout, "result": result})
            raise OSError(err_message(entry))
        data = bytes.fromhex(entry["ok"]["$b"])[:size]
        if data and data[0] == 0:
            data = data[1:]
        rec.hid_ops.append({"op": "read", "target": target, "size": size, "timeout": timeout,
                            "result": {"bytes": {"$b": data.hex()}}})
        if not data:
            rec.clock.sleep(timeout / 1000.0)
        return data

    def close(self):
        if self.opened:
            self.rec.hid_ops.append({"op": "close", "target": "hid:" + str(self.spec["path"])})
            self.opened = False


class FakeHidModule:
    def __init__(self, rec: Rec):
        self.rec = rec

    def enumerate(self, vid, pid):
        out = []
        for d in self.rec.hid_specs:
            if d["vid"] == vid and (pid == 0 or d["pid"] == pid):
                out.append({
                    "path": d["path"],
                    "vendor_id": d["vid"],
                    "product_id": d["pid"],
                    "interface_number": d["interface_number"],
                    "usage_page": d.get("usage_page", 0),
                    "usage": d.get("usage", 0),
                    "product_string": d.get("product", ""),
                    "serial_number": d.get("serial", ""),
                })
        return out

    def device(self):
        return FakeHidHandle(self.rec)


class FakeUsbDevice:
    def __init__(self, rec: Rec, spec: dict, target: str, claim_err=None):
        self.rec = rec
        self.spec = spec
        self.target = target
        self.claim_err = claim_err
        self.script = list(spec.get("script", []))
        self.pos = 0
        self.closed = False

    def is_kernel_driver_active(self, iface):
        return False

    def detach_kernel_driver(self, iface):
        pass

    def write(self, ep, data, timeout=0):
        data = bytes(data)
        if self.pos < len(self.script):
            entry = self.script[self.pos]
            self.pos += 1
            if entry.get("op") != "write":
                raise AssertionError(f"script bulk lech: gap {entry!r}")
        else:
            entry = None
        if entry is None:
            n = len(data)
            result = {"ok": n}
        elif "err" in entry:
            result = op_err(entry)
            self.rec.bulk_ops.append({"op": "write", "target": self.target, "ep": ep,
                                      "data": {"$b": data.hex()}, "timeout": timeout,
                                      "result": result})
            raise USBError(err_message(entry))
        else:
            ok = entry["ok"]
            if ok is True:
                n = len(data)
            else:
                n = min(int(ok["n"]), len(data))
            result = {"ok": n}
        self.rec.bulk_ops.append({"op": "write", "target": self.target, "ep": ep,
                                  "data": {"$b": data.hex()}, "timeout": timeout,
                                  "result": result})
        return n


class FakeUSB:
    def __init__(self, rec: Rec):
        self.rec = rec

    def find(self, idVendor=None, idProduct=None, backend=None):
        rec = self.rec
        spec = rec.bulk_spec
        pid_i = idProduct if isinstance(idProduct, int) else 0
        vid_i = idVendor if isinstance(idVendor, int) else 0
        target = f"bulk:{vid_i}:{pid_i}:0"
        mode = spec.get("find", "ok")
        if mode == "none":
            msg = f"không thấy thiết bị USB {vid_i:04x}:{pid_i:04x} (interface 0)"
            rec.bulk_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                                 "result": {"err": "not_found", "msg": msg}})
            return None
        if mode == "claim_err":
            msg = spec.get("claim_msg", "")
            rec.bulk_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                                 "result": {"err": "other", "msg": msg}})
            dev = FakeUsbDevice(rec, spec, target, claim_err=msg)
        else:
            rec.bulk_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                                 "result": {"ok": True}})
            dev = FakeUsbDevice(rec, spec, target)
        rec.usb_dev = dev
        return dev

    def claim_interface(self, dev, iface):
        if dev.claim_err is not None:
            raise USBError(dev.claim_err)

    def release_interface(self, dev, iface):
        self.dispose_resources(dev)

    def dispose_resources(self, dev):
        if dev is not None and not dev.closed:
            dev.closed = True
            self.rec.bulk_ops.append({"op": "close", "target": dev.target})


def install_fakes(rec: Rec):
    """Gan module gia `hid`, `usb`, `usb.core`, `usb.util` vao sys.modules."""
    sys.modules["hid"] = FakeHidModule(rec)
    u = FakeUSB(rec)
    usb_mod = types.ModuleType("usb")
    usb_mod.__path__ = []
    core = types.ModuleType("usb.core")
    util = types.ModuleType("usb.util")
    core.find = u.find
    util.claim_interface = u.claim_interface
    util.release_interface = u.release_interface
    util.dispose_resources = u.dispose_resources
    usb_mod.core = core
    usb_mod.util = util
    sys.modules["usb"] = usb_mod
    sys.modules["usb.core"] = core
    sys.modules["usb.util"] = util


# --------------------------------------------------------------------------- #
# Goi thiet bi
# --------------------------------------------------------------------------- #
def gen_bytes(spec):
    if "file" in spec:
        with open(os.path.join(ROOT, spec["file"]), "rb") as fh:
            return fh.read()
    g = spec["gen"]
    ln, seed = int(g["len"]), int(g["seed"])
    return bytes(((i * 7 + seed) & 0xFF) for i in range(ln))


def make_device(rec: Rec):
    return RL.LcdDevice(log=rec.logs.append)


def run_calls(rec: Rec, dev: RL.LcdDevice, calls, out_calls):
    for call in calls:
        m = call["m"]
        res = {"m": m}
        prog = []
        try:
            if m == "detect":
                res["ok"] = enc(dev.detect())
            elif m == "open":
                res["ok"] = enc(dev.open(call.get("pid"), bool(call.get("need_bulk", True))))
            elif m == "close":
                dev.close()
                res["ok"] = None
            elif m == "is_open":
                res["ok"] = bool(dev.is_open)
            elif m == "pid":
                res["ok"] = enc(dev.pid)
            elif m == "set_mode":
                dev.set_mode(call["mode"], call.get("index", 0))
                res["ok"] = None
            elif m == "set_brightness":
                dev.set_brightness(call["level"], bool(call.get("standby", False)))
                res["ok"] = None
            elif m == "init_hw_monitor":
                dev.init_hw_monitor(call["layout"], call["theme"])
                res["ok"] = None
            elif m == "update_telemetry":
                dev.update_telemetry(call["slot"], call["label"], call["value"])
                res["ok"] = None
            elif m == "delete_slot":
                res["ok"] = bool(dev.delete_slot(call["slot"], bool(call.get("reset_mode", True))))
            elif m == "delete_slots":
                failed = dev.delete_slots(call["slots"], progress=(
                    (lambda k, n, s: prog.append([k, n, s])) if call.get("progress") else None))
                res["ok"] = enc(failed)
                if call.get("progress"):
                    res["progress"] = enc(prog)
            elif m == "exit_flash":
                dev._exit_flash()
                res["ok"] = None
            elif m == "upload_jpeg":
                data = gen_bytes(call["jpeg"])
                dev.upload_jpeg(data, call["slot"], bool(call.get("show", True)),
                                progress=(prog.append if call.get("progress") else None))
                res["ok"] = None
                if call.get("progress"):
                    res["progress"] = enc(prog)
            else:
                raise AssertionError(f"call la: {m}")
        except Exception as exc:  # noqa: BLE001
            res = {"m": m, "err": type(exc).__name__, "msg": str(exc)}
            if m == "delete_slots" and call.get("progress"):
                res["progress"] = enc(prog)
            if m == "upload_jpeg" and call.get("progress"):
                res["progress"] = enc(prog)
        out_calls.append(res)


def run_device_scenario(scen):
    clock = FakeTime()
    RL.time = clock
    rec = Rec(scen, clock)
    install_fakes(rec)
    dev = make_device(rec)
    calls_out: list[dict] = []
    run_calls(rec, dev, scen.get("calls", []), calls_out)
    return {
        "ops": {"hid": rec.hid_ops, "bulk": rec.bulk_ops},
        "calls": calls_out,
        "sleeps": clock.sleeps,
        "logs": rec.logs,
    }


# --------------------------------------------------------------------------- #
# Runner live / slideshow
# --------------------------------------------------------------------------- #
class ScriptedStop:
    def __init__(self, clock: FakeTime, steps: int):
        self.clock = clock
        self.steps = steps
        self.waited = 0

    def is_set(self):
        return self.waited >= self.steps

    def wait(self, timeout):
        self.waited += 1
        self.clock.sleep(timeout)
        return False

    def set(self):
        self.waited = self.steps

    def clear(self):
        self.waited = 0


class FakeHub:
    def __init__(self, steps):
        self.steps = list(steps)
        self.pos = 0

    def read(self):
        if self.pos >= len(self.steps):
            raise RuntimeError("hết kịch bản cảm biến")
        st = self.steps[self.pos]
        self.pos += 1
        if "err" in st:
            raise RuntimeError(st["err"])
        return {k: tuple(v) for k, v in st["data"].items()}


def live_scenario_out(scen):
    clock = FakeTime()
    RL.time = clock
    rec = Rec(scen, clock)
    install_fakes(rec)
    dev = make_device(rec)
    calls_out: list[dict] = []
    updates: list = []
    run_calls(rec, dev, scen.get("pre_calls", []), calls_out)
    steps = scen["sensor_steps"]
    fake_hub = FakeHub(steps)
    old_hub = RL.SensorHub
    RL.SensorHub = lambda *a, **kw: fake_hub
    try:
        runner = RL.LiveRunner(dev, scen["cfg"], log=rec.logs.append)
        runner.stop_evt = ScriptedStop(clock, len(steps))
        runner.on_update = updates.append
        runner._run()
    finally:
        RL.SensorHub = old_hub
    return {
        "ops": {"hid": rec.hid_ops, "bulk": rec.bulk_ops},
        "calls": calls_out,
        "sleeps": clock.sleeps,
        "logs": rec.logs,
        "updates": enc(updates),
    }


def slideshow_scenario_out(scen):
    clock = FakeTime()
    RL.time = clock
    rec = Rec(scen, clock)
    install_fakes(rec)
    dev = make_device(rec)
    calls_out: list[dict] = []
    run_calls(rec, dev, scen.get("pre_calls", []), calls_out)
    runner = RL.SlideshowRunner(dev, log=rec.logs.append)
    runner.stop_evt = ScriptedStop(clock, scen["steps"])
    runner._run(scen["base"], scen["count"], scen["fps"])
    return {
        "ops": {"hid": rec.hid_ops, "bulk": rec.bulk_ops},
        "calls": calls_out,
        "sleeps": clock.sleeps,
        "logs": rec.logs,
    }


# --------------------------------------------------------------------------- #
# Anh
# --------------------------------------------------------------------------- #
def make_image(w, h, mode, kind, seed):
    img = Image.new("RGB", (w, h))
    px = img.load()
    for y in range(h):
        for x in range(w):
            r = (x * 3 + y * 5 + seed) & 255
            g = (x * 7 + y * 11 + seed * 3) & 255
            b = (x * 13 + y * 17 + seed * 5) & 255
            if kind == "solid":
                px[x, y] = ((seed * 17) & 255, (seed * 29) & 255, (seed * 43) & 255)
            else:
                px[x, y] = (r, g, b)
    if mode == "RGBA":
        rgba = img.convert("RGBA")
        ap = rgba.load()
        for y in range(h):
            for x in range(w):
                a = 0 if (x + y) % 5 == 0 else 255 if (x * 2 + y) % 3 else ((x * 37 + y * 53 + seed) & 255)
                r, g, b, _ = ap[x, y]
                ap[x, y] = (r, g, b, a)
        return rgba
    if mode == "L":
        return img.convert("L")
    if mode == "P":
        return img.convert("P", palette=Image.ADAPTIVE, colors=64)
    if mode == "LA":
        return img.convert("LA")
    return img


def save_src(name, img, exif_orientation=None):
    """Luu anh nguon; neu co EXIF orientation thi luu PNG kem eXIf (lossless)."""
    path = media_abs(name)
    if exif_orientation is not None:
        ex = Image.Exif()
        ex[0x0112] = int(exif_orientation)
        img.save(path, "PNG", exif=ex.tobytes())
    else:
        img.save(path)
    return media_rel(name)


def jpeg_meta(data: bytes):
    i, n = 0, len(data)
    dqt: dict[str, list[int]] = {}
    sof0 = None
    sos_ids: list[int] = []
    progressive = False
    while i + 1 < n:
        if data[i] != 0xFF:
            i += 1
            continue
        while i + 1 < n and data[i + 1] == 0xFF:
            i += 1
        if i + 1 >= n:
            break
        m = data[i + 1]
        if m in (0x00, 0x01, 0xD8, 0xD9) or 0xD0 <= m <= 0xD7:
            i += 2
            continue
        if i + 3 >= n:
            break
        seg = (data[i + 2] << 8) | data[i + 3]
        if m == 0xDB:
            p, end = i + 4, min(i + 2 + seg, n)
            while p < end:
                pq_tq = data[p]
                pq, tq = pq_tq >> 4, pq_tq & 15
                p += 1
                vals = []
                size = 2 if pq else 1
                for _ in range(64):
                    if p + size > n:
                        break
                    vals.append(int.from_bytes(data[p:p + size], "big") if pq else data[p])
                    p += size
                if len(vals) == 64:
                    dqt[str(tq)] = vals
        elif m == 0xC0 and i + 9 < n:
            prec = data[i + 4]
            h = (data[i + 5] << 8) | data[i + 6]
            w = (data[i + 7] << 8) | data[i + 8]
            nc = data[i + 9]
            comps = []
            for c in range(nc):
                o = i + 10 + c * 3
                if o + 3 <= n:
                    comps.append({"id": data[o], "hv": data[o + 1], "tq": data[o + 2]})
            sof0 = {"precision": prec, "width": w, "height": h, "components": comps}
        elif m == 0xC2:
            progressive = True
        elif m == 0xDA and i + 4 < n:
            nc = data[i + 4]
            for c in range(nc):
                o = i + 5 + c * 2
                if o < n:
                    sos_ids.append(data[o])
        i += 2 + seg
    return {"dqt": dqt, "sof0": sof0, "sos_ids": sos_ids, "progressive": progressive}


# --------------------------------------------------------------------------- #
# Cac kich ban
# --------------------------------------------------------------------------- #
def build_device_cases():
    cases = []

    def add(name, hid_devices, calls, bulk=None):
        cases.append({
            "name": name,
            "now": NOW,
            "hid": {"devices": hid_devices},
            "bulk": bulk or {"find": "ok", "script": []},
            "calls": calls,
        })

    P_G = 0x1D93
    P_E = 0x1C83

    def dev(path, pid, iface, script=None, open_err=None):
        return {"path": path, "vid": RL.ASUS_VID, "pid": pid, "interface_number": iface,
                "usage_page": 0, "usage": 0,
                "product": "ASUS LCD", "serial": f"S{pid:04x}", "open_err": open_err,
                "script": script or []}

    def W(ok=True):
        return {"op": "write", "ok": ok}

    def WE(kind, msg=""):
        return {"op": "write", "err": kind, "msg": msg}

    def R(data: bytes):
        return {"op": "read", "ok": {"$b": data.hex()}}

    def RE(kind="timeout", msg=""):
        return {"op": "read", "err": kind, "msg": msg}

    def pkt(*body):
        return RL._pkt(*body)

    def ack(prefix, idx=None):
        b = bytearray(65)
        b[0], b[1] = prefix[0], prefix[1]
        if idx is not None:
            b[3] = idx
        return bytes(b)

    # --- detect / open ---
    add("detect_no_device", [], [{"m": "detect"}, {"m": "is_open"}])
    add("detect_two_boards", [dev("h-a", P_G, 1), dev("h-b", P_E, 1), dev("h-c", P_G, 3)],
        [{"m": "detect"}])
    add("detect_ignores_other_pid",
        [dev("h-x", 0x1234, 1), dev("h-g", P_G, 1)],
        [{"m": "detect"}])
    add("open_no_device", [], [{"m": "open", "pid": None, "need_bulk": False}])
    add("open_prefers_interface_1",
        [dev("h-mi0", P_G, 0, [W()]), dev("h-mi1", P_G, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": False}, {"m": "pid"}, {"m": "is_open"}])
    add("open_prefers_interface_minus1",
        [dev("h-mi0", P_G, 0, [W()]), dev("h-mim1", P_G, -1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": False}, {"m": "pid"}])
    add("open_falls_back_first_device",
        [dev("h-mi0", P_G, 0, [W()]), dev("h-mi2", P_G, 2, [W()])],
        [{"m": "open", "pid": None, "need_bulk": False}, {"m": "is_open"}])
    add("open_explicit_pid_unknown_board",
        [dev("h-odd", 0x1234, 1, [W()])],
        [{"m": "open", "pid": 0x1234, "need_bulk": False}, {"m": "pid"}])
    add("open_pid_zero_means_detect",
        [dev("h-g", P_G, 1, [W()])],
        [{"m": "open", "pid": 0, "need_bulk": False}])
    add("open_extreme_pid_log",
        [dev("h-e", P_E, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": False}, {"m": "pid"}])
    add("open_hid_busy", [dev("h-b", P_G, 1, open_err={"err": "busy", "msg": "thiết bị đang bận"})],
        [{"m": "open", "pid": None, "need_bulk": False}, {"m": "is_open"}])
    add("open_hid_gone", [dev("h-g", P_G, 1, open_err={"err": "gone", "msg": "thiết bị đã rút"})],
        [{"m": "open", "pid": None, "need_bulk": False}])
    add("open_needs_bulk_ok",
        [dev("h-g", P_G, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": True},
         {"m": "set_brightness", "level": 80, "standby": False},
         {"m": "close"}])
    add("open_bulk_missing",
        [dev("h-g", P_G, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": True},
         {"m": "is_open"}, {"m": "close"}],
        bulk={"find": "none", "script": []})
    add("open_bulk_claim_error",
        [dev("h-g", P_G, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": True},
         {"m": "is_open"}, {"m": "close"}],
        bulk={"find": "claim_err", "claim_msg": "ACCESS_DENIED", "script": []})
    add("close_without_open", [], [{"m": "close"}, {"m": "is_open"}])
    add("open_twice_reopens_hid",
        [dev("h-g", P_G, 1, [W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "open", "pid": None, "need_bulk": False},
         {"m": "close"}])

    # --- set_mode / brightness / init ---
    sc = [W()] * 16
    add("set_mode_all_modes",
        [dev("h-g", P_G, 1, sc)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "set_mode", "mode": 0, "index": 0},
         {"m": "set_mode", "mode": 1, "index": 2},
         {"m": "set_mode", "mode": 2, "index": 5},
         {"m": "set_mode", "mode": 3, "index": 255},
         {"m": "set_mode", "mode": 4, "index": 300},
         {"m": "set_mode", "mode": 4, "index": -1},
         {"m": "set_mode", "mode": 9, "index": 0},
         {"m": "set_mode", "mode": -1, "index": 0},
         {"m": "close"}])
    add("set_mode_write_partial",
        [dev("h-g", P_G, 1, [W(), W({"n": 10}), W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "set_mode", "mode": 2, "index": 1},
         {"m": "set_mode", "mode": 0, "index": 0},
         {"m": "set_mode", "mode": 4, "index": 0},
         {"m": "close"}])
    add("set_mode_write_error_mid",
        [dev("h-g", P_G, 1, [W(), WE("other", "ghi HID lỗi"), W(), W(), W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "set_mode", "mode": 2, "index": 1},
         {"m": "set_mode", "mode": 0, "index": 0},
         {"m": "set_mode", "mode": 4, "index": 0},
         {"m": "close"}])
    add("set_mode_not_open",
        [], [{"m": "set_mode", "mode": 2, "index": 0}])
    add("set_brightness_range",
        [dev("h-g", P_G, 1, [W()] * 12)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "set_brightness", "level": -5, "standby": False},
         {"m": "set_brightness", "level": 0, "standby": True},
         {"m": "set_brightness", "level": 47, "standby": False},
         {"m": "set_brightness", "level": 100, "standby": True},
         {"m": "set_brightness", "level": 150, "standby": False},
         {"m": "close"}])
    add("set_brightness_not_open", [], [{"m": "set_brightness", "level": 50, "standby": False}])
    add("init_hw_monitor_layouts",
        [dev("h-g", P_G, 1, [W()] * 24)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "init_hw_monitor", "layout": 0, "theme": 0},
         {"m": "init_hw_monitor", "layout": 2, "theme": 1},
         {"m": "init_hw_monitor", "layout": 4, "theme": 3},
         {"m": "init_hw_monitor", "layout": 255, "theme": 300},
         {"m": "close"}])
    add("init_hw_monitor_fails_second_send",
        [dev("h-g", P_G, 1, [W(), WE("gone", "mất kết nối"), W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "init_hw_monitor", "layout": 1, "theme": 0},
         {"m": "close"}])
    add("init_hw_monitor_not_open", [], [{"m": "init_hw_monitor", "layout": 0, "theme": 0}])

    # --- telemetry ---
    add("telemetry_vietnamese_and_units",
        [dev("h-g", P_G, 1, [W()] * 20)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "update_telemetry", "slot": 0, "label": "Nhiệt độ CPU", "value": "49°C"},
         {"m": "update_telemetry", "slot": 1, "label": "RAM nóng nhất", "value": "40.2 °C"},
         {"m": "update_telemetry", "slot": 2, "label": "Công suất GPU", "value": "53 W"},
         {"m": "update_telemetry", "slot": 3, "label": "Quạt bơm", "value": "1200 RPM"},
         {"m": "update_telemetry", "slot": 4, "label": "Tốc độ bơm", "value": "3%"},
         {"m": "update_telemetry", "slot": 5, "label": "Nước", "value": "41.5℃"},
         {"m": "update_telemetry", "slot": 6, "label": "", "value": "--"},
         {"m": "update_telemetry", "slot": 7, "label": "Độ ẩm", "value": "120 °F"},
         {"m": "close"}])
    add("telemetry_long_strings",
        [dev("h-g", P_G, 1, [W()] * 10)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "update_telemetry", "slot": 0, "label": "Tổng hợp CPU Package (Tctl/Tdie)",
          "value": "12345678901234567890123456789012345678901234567890°C"},
         {"m": "update_telemetry", "slot": 1, "label": "9" * 40, "value": "9" * 43},
         {"m": "update_telemetry", "slot": 2, "label": "đ" * 20, "value": "°" * 60},
         {"m": "update_telemetry", "slot": 3, "label": "abc°Cdef", "value": "1 °C2 °C3"},
         {"m": "close"}])
    add("telemetry_panel_edge_values",
        [dev("h-g", P_G, 1, [W()] * 16)],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "update_telemetry", "slot": 0, "label": "X", "value": "49 °c"},
         {"m": "update_telemetry", "slot": 1, "label": "X", "value": "49° C"},
         {"m": "update_telemetry", "slot": 2, "label": "X", "value": "49°Cabc"},
         {"m": "update_telemetry", "slot": 3, "label": "X", "value": "℃"},
         {"m": "update_telemetry", "slot": 4, "label": "X", "value": "Â°C"},
         {"m": "update_telemetry", "slot": 5, "label": "X", "value": "Ệ"},
         {"m": "update_telemetry", "slot": 6, "label": "X", "value": "Nhiệt độ"},
         {"m": "update_telemetry", "slot": 63, "label": "Y", "value": "100%"},
         {"m": "update_telemetry", "slot": 300, "label": "", "value": ""},
         {"m": "close"}])
    add("telemetry_not_open", [], [{"m": "update_telemetry", "slot": 0, "label": "CPU", "value": "50°C"}])
    add("telemetry_write_error",
        [dev("h-g", P_G, 1, [W(), WE("gone", "HID bị rút")])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "update_telemetry", "slot": 0, "label": "CPU", "value": "50°C"},
         {"m": "update_telemetry", "slot": 1, "label": "RAM", "value": "40°C"},
         {"m": "close"}])

    # --- delete_slot(s) ---
    ACK03 = R(ack([0xEE, 0x13], 0x03))
    TIMEOUT80 = [{"op": "read", "burst_ms": 4000}]

    def del_one(reads, reset_mode=False):
        # drain, 72 01 01 slot, 73 03 00, _wait(4000, idx3=3), 72 01 00, [set_mode wallpaper]
        s = [RE("timeout"), W(), W()] + list(reads) + [W()]
        if reset_mode:
            s += [W(), W()]
        return s

    add("delete_slot_ack_ok",
        [dev("h-g", P_G, 1, del_one([ACK03], True))],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slot", "slot": 4, "reset_mode": True},
         {"m": "close"}])
    add("delete_slot_no_reset",
        [dev("h-g", P_G, 1, del_one([ACK03], False))],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slot", "slot": 4, "reset_mode": False},
         {"m": "close"}])
    add("delete_slot_timeout_ack",
        [dev("h-g", P_G, 1, del_one(TIMEOUT80, False))],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slot", "slot": 2, "reset_mode": False},
         {"m": "close"}])
    add("delete_slot_delayed_ack_after_wrong",
        [dev("h-g", P_G, 1, del_one([
            R(ack([0xEE, 0x13], 0x09)), R(ack([0x00, 0x13], 0x03)),
            R(bytes([0x00]) + ack([0xEE, 0x13], 0x03))], False))],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slot", "slot": 1, "reset_mode": False},
         {"m": "close"}])
    add("delete_slot_read_error",
        [dev("h-g", P_G, 1, [RE("timeout"), W(), W(), RE("gone", "mất HID")])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slot", "slot": 1, "reset_mode": True},
         {"m": "close"}])
    add("delete_slot_not_open",
        [], [{"m": "delete_slot", "slot": 0, "reset_mode": True}])

    wrong = R(ack([0xEE, 0x13], 0x07))
    add("delete_slots_mixed",
        [dev("h-g", P_G, 1,
             del_one([wrong, ACK03], False) + del_one(TIMEOUT80, False) + [W(), W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slots", "slots": [1, 2], "progress": True},
         {"m": "close"}])
    add("delete_slots_empty",
        [dev("h-g", P_G, 1, [W(), W()])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slots", "slots": [], "progress": True},
         {"m": "close"}])
    add("delete_slots_error_stops",
        [dev("h-g", P_G, 1,
             del_one([ACK03], False) + [RE("timeout"), W(), WE("gone", "rút")])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "delete_slots", "slots": [5, 6], "progress": True},
         {"m": "close"}])

    # --- exit_flash ---
    add("exit_flash_write_error_swallowed",
        [dev("h-g", P_G, 1, [WE("gone", "rút")])],
        [{"m": "open", "pid": None, "need_bulk": False},
         {"m": "exit_flash"}, {"m": "close"}])
    add("exit_flash_not_open",
        [], [{"m": "exit_flash"}])

    # --- upload_jpeg ---
    def make_up_file(name, w, h, quality, seed=1):
        img = make_image(w, h, "RGB", "grad", seed)
        data = RL.encode_jpeg(img, quality)
        path = media_abs(name)
        with open(path, "wb") as fh:
            fh.write(data)
        return media_rel(name), len(data)

    up_small, up_small_n = make_up_file("up_small.jpg", 48, 32, 80, seed=SEED)
    up_med, up_med_n = make_up_file("up_med.jpg", 160, 96, 90, seed=SEED + 1)
    up_big, up_big_n = make_up_file("up_big.jpg", 360, 200, 95, seed=SEED + 2)

    def upload_scripts(nchunks, *, fail_write=(), chunk_fail_bulk=None,
                       chunk_fail_kind="gone", chunk_partial=None, chunk_timeout=None,
                       final_timeout=False, exit_fail=False, show=True):
        fw = set(fail_write)
        hid: list = []
        bulk: list = []

        def w(name):
            if name in fw:
                hid.append(WE("gone", "HID lỗi " + name))
                return False
            hid.append(W())
            return True

        if exit_fail:
            fw.add("exit")

        hid.append(RE("timeout"))
        if not w("71"):
            return hid, bulk
        hid.append({"op": "read", "burst_ms": 1000})
        if not w("F1"):
            return hid, bulk
        hid.append(RE("timeout"))
        if not w("72"):
            return hid, bulk
        hid.append(RE("timeout"))
        if not w("73"):
            return hid, bulk
        hid.append(R(ack([0xEE, 0x13], 0x01)))
        if not w("7F"):
            return hid, bulk
        hid.append(RE("timeout"))

        for ci in range(nchunks):
            if chunk_fail_bulk == ci:
                if chunk_fail_kind == "timeout":
                    bulk.append({"op": "write", "err": "timeout", "msg": ""})
                else:
                    bulk.append({"op": "write", "err": chunk_fail_kind, "msg": "Bulk lỗi"})
                w("exit")
                return hid, bulk
            if chunk_partial == ci:
                bulk.append({"op": "write", "ok": {"n": 2048}})
                w("exit")
                return hid, bulk
            bulk.append({"op": "write", "ok": True})
            if chunk_timeout == ci:
                hid.append({"op": "read", "burst_ms": 2000})
                w("exit")
                return hid, bulk
            hid.append(R(ack([0xEE, 0x14])))

        if not w("73FF"):
            w("exit")
            return hid, bulk
        if final_timeout:
            hid.append({"op": "read", "burst_ms": 5000})
            w("exit")
            return hid, bulk
        hid.append(R(ack([0xEE, 0x13], 0xFF)))
        w("exit")
        if show:
            w("DC")
            w("51")
        return hid, bulk

    def add_upload(name, jpeg_spec, nbytes, nchunks, *, chunk_fail_bulk=None,
                   chunk_fail_kind="gone", chunk_partial=None, chunk_timeout=None,
                   final_timeout=False, fail_write=(), exit_fail=False,
                   slot=3, show=True, progress=True, bulk_find="ok"):
        hid, bulk = upload_scripts(
            nchunks, fail_write=fail_write, chunk_fail_bulk=chunk_fail_bulk,
            chunk_fail_kind=chunk_fail_kind, chunk_partial=chunk_partial,
            chunk_timeout=chunk_timeout, final_timeout=final_timeout,
            exit_fail=exit_fail, show=show)
        cases.append({
            "name": name,
            "now": NOW,
            "hid": {"devices": [dev("h-up", P_G, 1, hid)]},
            "bulk": {"find": bulk_find, "script": bulk},
            "calls": [{"m": "open", "pid": None, "need_bulk": False},
                      {"m": "upload_jpeg", "jpeg": jpeg_spec, "slot": slot,
                       "show": show, "progress": progress},
                      {"m": "close"}],
        })

    nch_small = (up_small_n + 4095) // 4096
    nch_med = (up_med_n + 4095) // 4096
    nch_big = (up_big_n + 4095) // 4096
    add_upload("upload_small_1chunk", {"file": up_small}, up_small_n, nch_small,
               slot=2, show=True)
    add_upload("upload_med_multichunk_hidden", {"file": up_med}, up_med_n, nch_med,
               slot=7, show=False)
    add_upload("upload_big_multichunk", {"file": up_big}, up_big_n, nch_big,
               slot=100, show=True)
    for ln in (1, 4096, 4097, 8192, 12288):
        nch = (ln + 4095) // 4096
        add_upload(f"upload_size_{ln}", {"gen": {"len": ln, "seed": (ln % 97) + 3 + SEED}},
                   ln, nch, slot=1, show=False, progress=True)
    add_upload("upload_bulk_partial_chunk", {"file": up_small}, up_small_n, nch_small,
               chunk_partial=0, slot=1, show=True)
    add_upload("upload_bulk_write_timeout", {"file": up_small}, up_small_n, nch_small,
               chunk_fail_bulk=0, chunk_fail_kind="timeout", slot=1, show=True)
    add_upload("upload_chunk_ack_timeout", {"file": up_med}, up_med_n, nch_med,
               chunk_timeout=1 if nch_med > 1 else 0, slot=1, show=True)
    add_upload("upload_final_ack_timeout", {"file": up_small}, up_small_n, nch_small,
               final_timeout=True, slot=1, show=True)
    add_upload("upload_hid_error_mid", {"file": up_med}, up_med_n, nch_med,
               fail_write={"51"}, slot=1, show=True)
    add_upload("upload_hid_error_early", {"file": up_small}, up_small_n, nch_small,
               fail_write={"72"}, slot=1, show=True)
    add_upload("upload_hid_exit_write_fails", {"file": up_small}, up_small_n, nch_small,
               exit_fail=True, slot=1, show=True)
    # empty jpeg -> loi truoc khi mo bulk
    cases.append({
        "name": "upload_empty_jpeg",
        "now": NOW,
        "hid": {"devices": [dev("h-up", P_G, 1, [])]},
        "bulk": {"find": "ok", "script": []},
        "calls": [{"m": "open", "pid": None, "need_bulk": False},
                  {"m": "upload_jpeg", "jpeg": {"gen": {"len": 0, "seed": 1 + SEED}},
                   "slot": 1, "show": True, "progress": True},
                  {"m": "close"}],
    })
    cases.append({
        "name": "upload_bulk_missing",
        "now": NOW,
        "hid": {"devices": [dev("h-up", P_G, 1, [])]},
        "bulk": {"find": "none", "script": []},
        "calls": [{"m": "open", "pid": None, "need_bulk": False},
                  {"m": "upload_jpeg", "jpeg": {"gen": {"len": 10, "seed": 1 + SEED}},
                   "slot": 1, "show": True, "progress": False},
                  {"m": "close"}],
    })
    cases.append({
        "name": "upload_not_open",
        "now": NOW,
        "hid": {"devices": []},
        "bulk": {"find": "none", "script": []},
        "calls": [{"m": "upload_jpeg", "jpeg": {"gen": {"len": 10, "seed": 1 + SEED}},
                   "slot": 1, "show": True, "progress": False}],
    })
    cases.append({
        "name": "upload_hid_lost_before_payload",
        "now": NOW,
        "hid": {"devices": [dev("h-up", P_G, 1, [RE("timeout"), WE("gone", "mất HID")])]},
        "bulk": {"find": "ok", "script": []},
        "calls": [{"m": "open", "pid": None, "need_bulk": False},
                  {"m": "upload_jpeg", "jpeg": {"gen": {"len": 10, "seed": 1 + SEED}},
                   "slot": 1, "show": True, "progress": False},
                  {"m": "close"}],
    })
    return cases


def build_live_cases():
    P_G = 0x1D93
    cases = []

    def dev(path, script):
        return {"path": path, "vid": RL.ASUS_VID, "pid": P_G, "interface_number": 1,
                "usage_page": 0, "usage": 0, "product": "ASUS LCD", "serial": "SL",
                "open_err": None, "script": script}

    def W():
        return {"op": "write", "ok": True}

    def WE(msg):
        return {"op": "write", "err": "gone", "msg": msg}

    def R(data):
        return {"op": "read", "ok": {"$b": data.hex()}}

    def RE():
        return {"op": "read", "err": "timeout"}

    def ack(prefix, idx=None):
        b = bytearray(65)
        b[0], b[1] = prefix[0], prefix[1]
        if idx is not None:
            b[3] = idx
        return bytes(b)

    def init_script(ok=True):
        # init_hw_monitor: DC, 52, DC, 51; set_mode HWMON
        if ok:
            return [W(), W(), W(), W()]
        return [W(), W(), WE("mất màn")]

    def row(sensor, label="", fmt=None, **kw):
        d = {"sensor": sensor, "label": label}
        if fmt is not None:
            d["fmt"] = fmt
        d.update(kw)
        return d

    def add(name, theme, interval, rows, sensor_steps, init_ok=True, extra_hid=None,
            pre_script=None, update_err_at=None):
        hid = list(pre_script or []) + (init_script(init_ok) if init_ok else [W(), W(), WE("mất màn")])
        # script write slot: du rong, chi chen loi o vi tri nhat dinh neu can
        if extra_hid:
            hid += extra_hid
        else:
            hid += [W()] * 64
        cases.append({
            "name": name,
            "now": NOW,
            "hid": {"devices": [dev("h-live", hid)]},
            "bulk": {"find": "ok", "script": []},
            "pre_calls": [{"m": "open", "pid": None, "need_bulk": False}],
            "cfg": {"live": {"theme": theme, "interval": interval, "rows": rows},
                    "water": {"source": "auto"}},
            "sensor_steps": sensor_steps,
        })

    # 1. theme 0, 3 dong: order [1,0,2]
    rows = [row("[Tổng hợp] CPU Package (Tctl/Tdie)", "CPU", "{:.0f}"),
            row("[Tổng hợp] RAM nóng nhất (SPD Hub)", "RAM", "{:.1f}"),
            row("[Cơ bản] GPU / Temp", "GPU", "{:.0f}")]
    steps = [
        {"data": {"[Tổng hợp] CPU Package (Tctl/Tdie)": [49.2, "°C"],
                  "[Tổng hợp] RAM nóng nhất (SPD Hub)": [40.25, "°C"],
                  "[Cơ bản] GPU / Temp": [61.7, "°C"]}},
        {"data": {"[Tổng hợp] CPU Package (Tctl/Tdie)": [55.0, "°C"],
                  "[Tổng hợp] RAM nóng nhất (SPD Hub)": [41.5, "°C"],
                  "[Cơ bản] GPU / Temp": [63.0, "°C"]}},
    ]
    add("live_theme0_three_rows", 0, 1.0, rows, steps)

    # 2. theme 3, 5 dong: order [1,2,0,3,4]
    rows5 = [row(f"S{i}", f"L{i}", "{:.0f}") for i in range(5)]
    data5 = {f"S{i}": [10.0 + i, "°C"] for i in range(5)}
    steps = [{"data": data5}, {"data": {f"S{i}": [20.0 + i, "%"] for i in range(5)}}]
    add("live_theme3_five_rows", 3, 1.5, rows5, steps)

    # 3. theme 0 cap 3: 5 dong chi lay 3; dong rong bi bo qua
    rows_extra = [row("A", "a"), row("", "rong"), row("B", "b"),
                  row(None, "rong2"), row("C", "c"), row("D", "d")]
    data = {"A": [1.0, "W"], "B": [2.0, "%"], "C": [3.0, "RPM"], "D": [4.0, ""]}
    add("live_skip_empty_rows_cap", 0, 1.0, rows_extra, [{"data": data}])

    # 4. thieu cam bien -> log mot lan; val None -> "--" khong log
    rows = [row("Co", "Co"), row("Thieu", "Thieu"), row("NoneVal", "NV")]
    steps = [
        {"data": {"Co": [12.0, "°C"], "NoneVal": [None, "°C"]}},
        {"data": {"Co": [13.0, "°C"], "NoneVal": [None, "°C"]}},
        {"data": {"Co": [14.0, "°C"], "Thieu": [1.5, "W"], "NoneVal": [None, "°C"]}},
    ]
    add("live_missing_and_none", 0, 1.0, rows, steps)

    # 5. fps + alt_sensor
    fps = RL.VIRTUAL_FPS
    rows = [row(fps, "FPS", "{:.0f}", alt_sensor="AltKey", alt_label="Alt"),
            row("X", "X", "{:.2f}")]
    steps = [
        {"data": {fps: [None, ""], "AltKey": [144.0, ""], "X": [1.234, "°C"]}},
        {"data": {fps: [120.0, ""], "AltKey": [99.0, ""], "X": [2.345, "°C"]}},
        {"data": {"AltKey": [60.0, ""], "X": [3.456, "°C"]}},
    ]
    add("live_fps_alt_sensor", 0, 1.0, rows, steps)

    # 6. update_telemetry loi giua chung -> push=false, van on_update
    rows = [row("A", "a"), row("B", "b")]
    steps = [{"data": {"A": [1.0, "°C"], "B": [2.0, "°C"]}},
             {"data": {"A": [3.0, "°C"], "B": [4.0, "°C"]}}]
    hid = [W(), W(), W(), W(),  # init
           W(),                 # tick1 row a
           WE("mất kết nối màn main"),
           ] + [W()] * 20
    cases.append({
        "name": "live_update_error_stops_push",
        "now": NOW,
        "hid": {"devices": [dev("h-live", hid)]},
        "bulk": {"find": "ok", "script": []},
        "pre_calls": [{"m": "open", "pid": None, "need_bulk": False}],
        "cfg": {"live": {"theme": 0, "interval": 1.0, "rows": rows}},
        "sensor_steps": steps,
    })

    # 7. init_hw_monitor loi -> push=false tu dau, van doc cam bien
    add("live_init_fails_no_push", 0, 1.0, rows, [{"data": {"A": [1.0, "°C"], "B": [2.0, "°C"]}}],
        init_ok=False)

    # 8. hub.read loi roi noi lai
    steps = [{"err": "boom cảm biến"}, {"err": "lỗi lần hai"},
             {"data": {"A": [5.0, "°C"], "B": [6.0, "°C"]}}]
    add("live_hub_error_then_recover", 0, 1.0, rows, steps)

    # 9. interval 0.2 -> luon doi toi thieu 0.2
    add("live_interval_min", 0, 0.2, rows, [{"data": {"A": [1.0, "°C"], "B": [2.0, "°C"]}}])

    # 10. interval 2.0, float
    add("live_interval_float", 0, 2.5, rows,
        [{"data": {"A": [1.0, "°C"], "B": [2.0, "°C"]}},
         {"data": {"A": [1.0, "°C"], "B": [2.0, "°C"]}}])

    # 11. theme am (-1 % 4 = 3)
    rows5 = [row(f"S{i}", f"L{i}", "{:.0f}") for i in range(5)]
    data5 = {f"S{i}": [i, "°C"] for i in range(5)}
    add("live_theme_negative", -1, 1.0, rows5, [{"data": data5}])

    # 12. theme ngoai 0..3 (5 % 4 = 1 -> cap 3)
    add("live_theme_out_of_range", 5, 1.0, rows5, [{"data": data5}])

    # 13. fmt None/""/custom, don vi W/%/RPM/bo trong (guess_unit)
    rows = [row("A", "A", None), row("B", "B", ""), row("C", "C", "{:>6}"),
            row("D", "D", "{:.1f}"), row("E", "E", "{:.0f}")]
    data = {"A": [52.7, "°C"], "B": [3.0, "%"], "C": [1200.0, "RPM"],
            "D": [1.25, "W"], "E": [42.0, ""]}
    add("live_fmt_variants", 3, 1.0, rows, [{"data": data}])

    return cases


def build_slideshow_cases():
    P_G = 0x1D93
    cases = []

    def dev(script):
        return {"path": "h-ss", "vid": RL.ASUS_VID, "pid": P_G, "interface_number": 1,
                "usage_page": 0, "usage": 0, "product": "ASUS LCD", "serial": "SS",
                "open_err": None, "script": script}

    def W():
        return {"op": "write", "ok": True}

    def WE(msg):
        return {"op": "write", "err": "gone", "msg": msg}

    def add(name, base, count, fps, steps, script=None, opened=True):
        cases.append({
            "name": name,
            "now": NOW,
            "hid": {"devices": [dev(script if script is not None else [W()] * (2 * steps + 4))]},
            "bulk": {"find": "ok", "script": []},
            "pre_calls": ([{"m": "open", "pid": None, "need_bulk": False}] if opened else []),
            "base": base, "count": count, "fps": fps, "steps": steps,
        })

    add("slideshow_basic", 10, 3, 5.0, 7)
    add("slideshow_fps_low_clamp", 0, 2, 0.1, 3)
    add("slideshow_fps_high_clamp", 1, 2, 100.0, 4)
    add("slideshow_fps_zero", 5, 1, 0.0, 2)
    add("slideshow_write_error_stops", 2, 5, 10.0, 4,
        script=[W(), W(), W(), W(), WE("mất HID")])
    add("slideshow_not_open", 0, 2, 5.0, 2, script=[], opened=False)
    return cases


def build_image_cases():
    # anh nguon
    srcs = {}
    specs = [
        ("rgb_grad", 320, 240, "RGB", "grad", 1 + SEED),
        ("rgb_solid", 720, 1280, "RGB", "solid", 2 + SEED),
        ("rgba_alpha", 200, 300, "RGBA", "grad", 3 + SEED),
        ("gray_L", 320, 180, "L", "grad", 4 + SEED),
        ("palette_P", 160, 120, "P", "grad", 5 + SEED),
        ("wide", 400, 100, "RGB", "grad", 6 + SEED),
        ("tall", 90, 400, "RGB", "grad", 7 + SEED),
        ("tiny", 7, 5, "RGB", "grad", 8 + SEED),
        ("gray_alpha_LA", 180, 140, "LA", "grad", 9 + SEED),
    ]
    for name, w, h, mode, kind, seed in specs:
        img = make_image(w, h, mode, kind, seed)
        srcs[name] = save_src(f"src_{name}.png", img)
    for name, orient in (("exif3", 3), ("exif6", 6), ("exif8", 8)):
        img = make_image(200, 120, "RGB", "grad", 9 + SEED)
        srcs[name] = save_src(f"src_{name}.png", img, exif_orientation=orient)

    lines = []

    # prepare_image
    prep_cases = [
        ("cover_land", "rgb_grad", "cover", 0, 90, 160),
        ("cover_port_720", "rgb_solid", "cover", 0, 720, 1280),
        ("fit_land", "rgb_grad", "fit", 0, 120, 200),
        ("stretch_land", "rgb_grad", "stretch", 0, 100, 100),
        ("other_fit_cover", "rgb_grad", "bogus", 0, 90, 160),
        ("rgba_cover", "rgba_alpha", "cover", 0, 90, 160),
        ("rgba_fit", "rgba_alpha", "fit", 0, 80, 120),
        ("gray_stretch", "gray_L", "stretch", 0, 80, 60),
        ("palette_cover", "palette_P", "cover", 0, 72, 128),
        ("rot90_wide", "wide", "cover", 90, 90, 160),
        ("rot180_wide", "wide", "fit", 180, 90, 160),
        ("rot270_tall", "tall", "stretch", 270, 90, 160),
        ("rot30_wide", "wide", "cover", 30, 90, 160),
        ("rot_minus45", "rgb_grad", "fit", -45, 80, 80),
        ("exif3_cover", "exif3", "cover", 0, 90, 160),
        ("exif6_fit", "exif6", "fit", 0, 90, 160),
        ("exif8_stretch", "exif8", "stretch", 0, 90, 160),
        ("tiny_stretch", "tiny", "stretch", 0, 40, 40),
        ("la_cover", "gray_alpha_LA", "cover", 0, 90, 160),
        ("la_fit_rot90", "gray_alpha_LA", "fit", 90, 60, 90),
    ]
    for name, src, fit, rotate, w, h in prep_cases:
        img = Image.open(os.path.join(ROOT, srcs[src]))
        img.load()
        out = RL.prepare_image(img, fit, rotate, w, h)
        out_name = f"prep_{name}.png"
        out.save(media_abs(out_name))
        lines.append(("lcd.prepare_image",
                      {"name": name, "src": srcs[src], "fit": fit, "rotate": rotate,
                       "w": w, "h": h},
                      {"file": media_rel(out_name), "size": [out.width, out.height],
                       "mode": out.mode}))

    # encode_jpeg
    enc_srcs = {}
    for name, w, h, seed in (("small", 48, 32, 11 + SEED), ("odd", 37, 23, 12 + SEED),
                             ("med", 160, 96, 13 + SEED), ("wide", 240, 70, 14 + SEED)):
        img = make_image(w, h, "RGB", "grad", seed)
        enc_srcs[name] = save_src(f"encsrc_{name}.png", img)
    jpg_cases = [("small_q10", "small", 10), ("small_q50", "small", 50),
                 ("small_q90", "small", 90), ("small_q100", "small", 100),
                 ("odd_q75", "odd", 75), ("med_q85", "med", 85),
                 ("wide_q95", "wide", 95), ("small_q1_clamp", "small", 1),
                 ("small_q150_clamp", "small", 150), ("med_q0_clamp", "med", 0),
                 ("small_q-5_clamp", "small", -5)]
    for name, src, q in jpg_cases:
        img = Image.open(os.path.join(ROOT, enc_srcs[src])).convert("RGB")
        data = RL.encode_jpeg(img, q)
        jname = f"enc_{name}.jpg"
        with open(media_abs(jname), "wb") as fh:
            fh.write(data)
        meta = jpeg_meta(data)
        lines.append(("lcd.encode_jpeg",
                      {"name": name, "src": enc_srcs[src], "quality": q},
                      {"file": media_rel(jname), "size": len(data), "meta": meta}))

    # patch_jfif_component_ids
    def sof0_seg(ids, hv=(0x22, 0x11, 0x11)):
        n = len(ids)
        body = bytes([8, 0, 16, 0, 16, n])
        for i, cid in enumerate(ids):
            body += bytes([cid, hv[i % len(hv)], i % 2])
        return b"\xff\xc0" + (len(body) + 2).to_bytes(2, "big") + body

    def sos_seg(ids):
        body = bytes([len(ids)]) + b"".join(bytes([c, 0]) for c in ids) + bytes([0, 63, 0])
        return b"\xff\xda" + (len(body) + 2).to_bytes(2, "big") + body

    def app0(length=16):
        return b"\xff\xe0" + length.to_bytes(2, "big") + b"JFIF\x00" + bytes(length - 7)

    sample_jpeg = RL.encode_jpeg(Image.open(os.path.join(ROOT, enc_srcs["small"])), 80)
    patch_cases = [
        ("sof0_012", b"\xff\xd8" + sof0_seg([0, 1, 2]) + sos_seg([0, 1, 2]) + b"\xff\xd9"),
        ("sof0_123_noop", b"\xff\xd8" + sof0_seg([1, 2, 3]) + sos_seg([1, 2, 3]) + b"\xff\xd9"),
        ("sof0_fff_padding", b"\xff\xd8\xff\xff\xff\xc0" +
         sof0_seg([0, 1, 2])[2:] + b"\xff\xd9"),
        ("with_app0", b"\xff\xd8" + app0(16) + sof0_seg([0, 1, 2]) + sos_seg([0, 1, 2]) +
         b"\x12\x34\xff\xd9"),
        ("restart_markers", b"\xff\xd8" + sof0_seg([0, 1, 2]) + b"\xff\xd0\xff\xd7" +
         sos_seg([0, 1, 2]) + b"\x01\x02"),
        ("truncated_sof", b"\xff\xd8\xff\xc0\x00\x10\x08\x00"),
        ("truncated_header", b"\xff\xd8\xff\xc0\x00"),
        ("ends_ff", b"\xff\xd8" + sof0_seg([0, 1, 2]) + b"\xff"),
        ("only_ff", b"\xff"),
        ("empty", b""),
        ("padded_real", sample_jpeg),
        ("gone_bytes", b"\x00\x01\x02\xff\xd8\xff\xc0"),
    ]
    for name, data in patch_cases:
        out = bytes(RL.patch_jfif_component_ids(bytearray(data)))
        lines.append(("lcd.patch_component_ids",
                      {"name": name, "data": {"$b": data.hex()}},
                      {"$b": out.hex()}))
    return lines


# --------------------------------------------------------------------------- #
def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    media_dir()

    # fps_pm gia: LiveRunner co the import khi co dong FPS
    fps_fake = types.ModuleType("fps_pm")
    fps_fake.acquire = lambda log=None: None
    fps_fake.release = lambda: None
    fps_fake.current_fps = lambda: None
    sys.modules["fps_pm"] = fps_fake

    names = []
    with open(args.out, "w", encoding="utf-8") as fh:
        def emit(fn, scen, out):
            rec = {"fn": fn, "args": [enc(scen)], "out": enc(out)}
            fh.write(json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n")
            names.append(scen["name"])

        for scen in build_device_cases():
            emit("lcd.device", scen, run_device_scenario(scen))
        for scen in build_live_cases():
            emit("lcd.live", scen, live_scenario_out(scen))
        for scen in build_slideshow_cases():
            emit("lcd.slideshow", scen, slideshow_scenario_out(scen))
        for fn, scen, out in build_image_cases():
            emit(fn, scen, out)

    print(f"{len(names)} case, seed={SEED}")
    for n in names:
        print(f"  {n}")


if __name__ == "__main__":
    main()
