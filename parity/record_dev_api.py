#!/usr/bin/env python3
"""Ghi hanh vi noi thiet bi cua backend (`astryx_api.py`) cho parity Rust.

Mo phong bus HID/USB bang thiet bi gia, chay that `AstryxController` /
`AstryxJsApi` cua ban Python, roi ghi:
- ket qua tung loi goi API (chuoi canon JSON),
- `applied` sau moi ca + file config da luu,
- trinh tu thao tac ra thiet bi (mo/ghi/doc/feature/dong) da chuan hoa.

`--seed N --out <file>`: cung seed ra cung file tung byte. Anh/thu muc tam nam
trong `rust/target/parity-dev-api/<seed>/`.
"""
from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import shutil
import sys
import threading
import time
import types

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
if os.path.join(ROOT, "parity") not in sys.path:
    sys.path.insert(0, os.path.join(ROOT, "parity"))

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import astryx_api as API  # noqa: E402
import aqua_ctl as AC  # noqa: E402
import aqua_d5next as AD5  # noqa: E402
import aqua_leakshield as ALK  # noqa: E402
import rog_lcd as RL  # noqa: E402
import ui_extras as UX  # noqa: E402
import record_dev_aqua as RDA  # noqa: E402

SEED = 1
NOW = 1_766_000_000.0
LCD_VID = 0x0B05
LCD_PID = 0x1D93
BASE_DIR = "rust/target/parity-dev-api"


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


class FakeClock:
    def __init__(self, wall=NOW, mono=0.0):
        self.wall = float(wall)
        self.mono = float(mono)
        self.sleeps: list[float] = []

    def monotonic(self):
        return self.mono

    def time(self):
        return self.wall

    def sleep(self, seconds):
        s = float(seconds)
        self.sleeps.append(s)
        self.mono += s
        self.wall += s


class FakeTimeModule:
    def __init__(self, clock):
        self.clock = clock

    def time(self):
        return self.clock.wall

    def monotonic(self):
        return self.clock.mono

    def sleep(self, seconds):
        self.clock.sleep(seconds)


def err_of(entry):
    return {"err": str(entry.get("err", "other")), "msg": str(entry.get("msg", ""))}


def raise_of(entry):
    e = err_of(entry)
    raise OSError(e["msg"])


def result_err(kind, msg):
    return {"err": str(kind), "msg": str(msg)}


class Rec:
    def __init__(self, scen, clock):
        self.clock = clock
        self.hid_specs = copy.deepcopy([d for d in scen.get("devices", []) if d.get("bus", "hid") == "hid"])
        self.bulk_specs = copy.deepcopy([d for d in scen.get("devices", []) if d.get("bus") == "bulk"])
        self.hid_ops: list[dict] = []
        self.bulk_ops: list[dict] = []
        self.logs: list[str] = []


def target_of(spec):
    if spec.get("bus") == "bulk":
        return "bulk:{:04x}:{:04x}:{}".format(int(spec["vid"]), int(spec["pid"]), int(spec.get("interface", 0)))
    return "hid:" + str(spec["path"])


def kind_of(spec):
    k = spec.get("kind")
    if k:
        return str(k)
    if spec.get("bus") == "bulk":
        return "mb-lcd"
    if int(spec.get("pid", 0)) == AC.D5_PID:
        return "d5next"
    if int(spec.get("pid", 0)) == AC.LEAK_PID:
        return "leakshield"
    return "mb-lcd"


class FakeHidHandle:
    def __init__(self, hid):
        self.hid = hid
        self.rec = hid.rec
        self.spec = None
        self.scripts = {}
        self.report = bytearray()
        self.opened = False

    def _log(self, op):
        self.rec.hid_ops.append(op)

    def _target(self):
        return target_of(self.spec)

    def _next(self, name):
        lst = self.scripts.get(name)
        if lst:
            return lst.pop(0)
        return None

    def open_path(self, path):
        rec = self.rec
        spec = next((d for d in rec.hid_specs if d.get("path") == path), None)
        target = "hid:" + str(path)
        if spec is None:
            res = result_err("not_found", f"không thấy thiết bị HID {path}")
            rec.hid_ops.append({"op": "open", "target": target, "kind": "mb-lcd", "result": res})
            raise OSError(res["msg"])
        oe = spec.get("open_err")
        if oe:
            res = err_of(oe)
            rec.hid_ops.append({"op": "open", "target": target, "kind": kind_of(spec), "result": res})
            raise OSError(res["msg"])
        rec.hid_ops.append({"op": "open", "target": target, "kind": kind_of(spec), "result": {"ok": True}})
        self.spec = spec
        self.scripts = {k: copy.deepcopy(v) for k, v in (spec.get("scripts") or {}).items()}
        self.report = bytearray.fromhex(spec.get("report", "")) if spec.get("report") else bytearray()
        self.opened = True

    def close(self):
        if self.opened and self.spec is not None:
            self.rec.hid_ops.append({"op": "close", "target": self._target()})
            self.opened = False

    def _is_aqua(self):
        return self.spec is not None and kind_of(self.spec) in ("d5next", "leakshield")

    def _valid_cfg(self, data):
        if not self._is_aqua():
            return False
        if len(data) != len(self.report) or not data:
            return False
        try:
            return data[0] == AC.CFG_REPORT_ID and AC.report_crc_ok(bytes(data))
        except Exception:
            return False

    def _store_cfg(self, data):
        if self._is_aqua() and self._valid_cfg(data):
            self.report = bytearray(data)

    def write(self, data):
        data = bytes(data)
        target = self._target()
        entry = self._next("write_script")
        if entry is None:
            if self._is_aqua():
                if data == AC.SAVE_REPORT:
                    res = {"ok": len(data)}
                elif self._valid_cfg(data):
                    self.report = bytearray(data)
                    res = {"ok": len(data)}
                else:
                    res = {"ok": len(data)}
            else:
                res = {"ok": len(data)}
            n = int(res["ok"])
        elif isinstance(entry, dict) and entry.get("err"):
            res = err_of(entry)
            self.rec.hid_ops.append({"op": "write", "target": target, "ep": None,
                                     "data": data, "timeout": 0, "result": res})
            raise OSError(res["msg"])
        else:
            if entry.get("ok") is False:
                n = int(entry.get("n", 0))
            else:
                n = int(entry.get("n", len(data)))
            res = {"ok": n}
            if self._is_aqua() and n >= len(data):
                self._store_cfg(data)
        self.rec.hid_ops.append({"op": "write", "target": target, "ep": None,
                                 "data": data, "timeout": 0, "result": res})
        return n

    def read(self, size, timeout):
        target = self._target()
        entry = self._next("read_script")
        if entry is None:
            data = b""
        elif entry.get("err"):
            if entry.get("err") == "timeout":
                data = b""
            else:
                res = err_of(entry)
                self.rec.hid_ops.append({"op": "read", "target": target, "ep": None,
                                         "max": size, "timeout": timeout, "result": res})
                raise OSError(res["msg"])
        else:
            data = bytes.fromhex(entry.get("bytes", ""))[:size]
            if data and data[0] == 0:
                data = data[1:]
        self.rec.hid_ops.append({"op": "read", "target": target, "ep": None,
                                 "max": size, "timeout": timeout,
                                 "result": {"ok": data}})
        if not data:
            self.rec.clock.sleep(timeout / 1000.0)
        return data

    def get_feature(self, rid, length):
        target = self._target()
        entry = self._next("get_script")
        if entry is None:
            if self._is_aqua():
                raw = bytes(self.report[:length])
            else:
                raw = bytes(length)
        elif entry.get("err"):
            res = err_of(entry)
            self.rec.hid_ops.append({"op": "get_feature", "target": target,
                                     "report": rid, "len": length, "result": res})
            raise OSError(res["msg"])
        else:
            raw = bytes.fromhex(entry.get("bytes", ""))[:length]
        self.rec.hid_ops.append({"op": "get_feature", "target": target,
                                 "report": rid, "len": length,
                                 "result": {"ok": raw}})
        return list(raw)

    # Interface cua aqua_ctl (ten khac hidapi cua rog_lcd).
    def get_feature_report(self, rid, length):
        return self.get_feature(rid, length)

    def send_feature(self, data):
        data = bytes(data)
        target = self._target()
        entry = self._next("send_script")
        if entry is None:
            if self._is_aqua():
                if data == AC.SAVE_REPORT:
                    res = {"ok": len(data)}
                elif self._valid_cfg(data):
                    self.report = bytearray(data)
                    res = {"ok": len(data)}
                else:
                    res = {"ok": len(data)}
            else:
                res = {"ok": len(data)}
            n = int(res["ok"])
        elif entry.get("err"):
            res = err_of(entry)
            self.rec.hid_ops.append({"op": "send_feature", "target": target,
                                     "data": data, "result": res})
            raise OSError(res["msg"])
        else:
            n = int(entry.get("n", len(data)))
            res = {"ok": n}
            if self._is_aqua() and n >= len(data):
                self._store_cfg(data)
        self.rec.hid_ops.append({"op": "send_feature", "target": target,
                                 "data": data, "result": res})
        return n

    def send_feature_report(self, data):
        return self.send_feature(data)


class FakeHidModule:
    def __init__(self, rec):
        self.rec = rec

    def enumerate(self, vid, pid):
        out = []
        for d in self.rec.hid_specs:
            if int(d["vid"]) == int(vid) and (int(pid) == 0 or int(d["pid"]) == int(pid)):
                out.append({
                    "path": d["path"],
                    "vendor_id": int(d["vid"]),
                    "product_id": int(d["pid"]),
                    "interface_number": int(d.get("interface_number", -1)),
                    "usage_page": int(d.get("usage_page", 0)),
                    "usage": int(d.get("usage", 0)),
                    "product_string": str(d.get("product", "")),
                    "serial_number": str(d.get("serial", "")),
                })
        return out

    def device(self):
        return FakeHidHandle(self)


class FakeUsbDev:
    def __init__(self, rec, spec):
        self.rec = rec
        self.spec = spec
        self.scripts = {k: copy.deepcopy(v) for k, v in (spec.get("scripts") or {}).items()}
        self.closed = False

    def _next(self, name):
        lst = self.scripts.get(name)
        if lst:
            return lst.pop(0)
        return None

    def write(self, ep, data, timeout=0):
        data = bytes(data)
        target = target_of(self.spec)
        entry = self._next("write_script")
        if entry is None:
            n = len(data)
            res = {"ok": n}
        elif entry.get("err"):
            res = err_of(entry)
            self.rec.bulk_ops.append({"op": "write", "target": target, "ep": ep,
                                      "data": data, "timeout": timeout, "result": res})
            raise OSError(res["msg"])
        else:
            n = int(entry.get("n", len(data)))
            res = {"ok": n}
        self.rec.bulk_ops.append({"op": "write", "target": target, "ep": ep,
                                  "data": data, "timeout": timeout, "result": res})
        return n

    def read(self, ep, size, timeout=0):
        target = target_of(self.spec)
        entry = self._next("read_script")
        if entry is None:
            res = result_err("timeout", "Hết thời gian chờ thiết bị")
            self.rec.bulk_ops.append({"op": "read", "target": target, "ep": ep,
                                      "max": size, "timeout": timeout, "result": res})
            raise OSError(res["msg"])
        if entry.get("err"):
            res = err_of(entry)
            self.rec.bulk_ops.append({"op": "read", "target": target, "ep": ep,
                                      "max": size, "timeout": timeout, "result": res})
            raise OSError(res["msg"])
        data = bytes.fromhex(entry.get("bytes", ""))[:size]
        self.rec.bulk_ops.append({"op": "read", "target": target, "ep": ep,
                                  "max": size, "timeout": timeout,
                                  "result": {"ok": data}})
        return data


class FakeUSB:
    def __init__(self, rec):
        self.rec = rec

    def find(self, idVendor=None, idProduct=None, backend=None):
        rec = self.rec
        vid = int(idVendor) if isinstance(idVendor, int) else 0
        pid = int(idProduct) if isinstance(idProduct, int) else 0
        spec = next((d for d in rec.bulk_specs if int(d["vid"]) == vid and int(d["pid"]) == pid), None)
        target = "bulk:{:04x}:{:04x}:0".format(vid, pid)
        if spec is None:
            msg = f"không thấy thiết bị USB {vid:04x}:{pid:04x} (interface 0)"
            rec.bulk_ops.append({"op": "open", "target": target, "kind": "mb-lcd",
                                 "result": result_err("not_found", msg)})
            return None
        oe = spec.get("open_err")
        if oe:
            res = err_of(oe)
            rec.bulk_ops.append({"op": "open", "target": target,
                                 "kind": kind_of(spec), "result": res})
            raise OSError(res["msg"])
        rec.bulk_ops.append({"op": "open", "target": target,
                             "kind": kind_of(spec), "result": {"ok": True}})
        return FakeUsbDev(rec, spec)

    def claim_interface(self, dev, iface):
        return None

    def release_interface(self, dev, iface):
        self.dispose_resources(dev)

    def dispose_resources(self, dev):
        if dev is not None and not dev.closed:
            dev.closed = True
            self.rec.bulk_ops.append({"op": "close", "target": target_of(dev.spec)})


class _StopRun(BaseException):
    pass


def _quiet_thread_excepthook(args):
    if args.exc_type is _StopRun:
        return
    _old_thread_excepthook(args)


_old_thread_excepthook = threading.excepthook
threading.excepthook = _quiet_thread_excepthook


class ManualHub:
    """SensorHub gia cho LiveRunner trong parity: moi vong phai duoc test tha."""

    def __init__(self):
        self.cv = threading.Condition()
        self.allow = False
        self.stopped = False
        self.waiting = False
        self.started = False

    def read(self):
        with self.cv:
            self.started = True
            self.waiting = True
            self.cv.notify_all()
            while not self.allow and not self.stopped:
                self.cv.wait(0.1)
            if self.stopped:
                raise _StopRun()
            self.allow = False
            self.waiting = False
            self.cv.notify_all()
        return {}

    def release_one(self):
        with self.cv:
            self.allow = True
            self.cv.notify_all()

    def stop(self):
        with self.cv:
            self.stopped = True
            self.allow = True
            self.cv.notify_all()


class ManualEvent:
    def __init__(self, manual):
        self.manual = manual
        self._set = False

    def is_set(self):
        return self._set

    def set(self):
        self._set = True
        hub = self.manual.hub
        if hub is not None:
            hub.stop()

    def clear(self):
        self._set = False

    def wait(self, timeout=None):
        return self._set


class ManualLiveRunner:
    """Dieu khien LiveRunner Python theo tung vong, khong de luong chay voi FakeClock."""

    def __init__(self, rl, runner):
        self.rl = rl
        self.runner = runner
        self.hub = None
        self.ev = ManualEvent(self)
        self.old_hub_cls = rl.SensorHub
        runner.stop_evt = self.ev
        runner.start = self.start
        runner.stop = self.stop

    def _wait_blocked(self, th, timeout=8.0):
        import time as _t
        end = _t.monotonic() + timeout
        while _t.monotonic() < end:
            hub = self.hub
            if hub is not None:
                with hub.cv:
                    if hub.started and hub.waiting and not hub.allow:
                        return True
            if not th.is_alive():
                return False
            _t.sleep(0.001)
        return False

    def start(self):
        # Giong LiveRunner.start: dung ban cu, xoa co, mo luong moi.
        self.stop()
        self.hub = ManualHub()
        self.ev._set = False
        hub = self.hub
        self.rl.SensorHub = lambda *a, **k: hub
        self.runner.stop_evt = self.ev
        th = threading.Thread(target=self.runner._run, daemon=True)
        self.runner.thread = th
        th.start()
        self._wait_blocked(th)

    def stop(self):
        self.ev.set()
        th = getattr(self.runner, "thread", None)
        if th is not None and th.is_alive():
            th.join(timeout=3.0)
        self.runner.thread = None

    def step_one(self):
        import time as _t
        th = self.runner.thread
        if th is None or not th.is_alive():
            return False
        hub = self.hub
        if hub is None:
            return False
        deadline = _t.monotonic() + 8.0
        with hub.cv:
            if hub.stopped:
                return False
            hub.allow = True
            hub.cv.notify_all()
        while _t.monotonic() < deadline:
            with hub.cv:
                if hub.stopped:
                    return False
                if hub.waiting and not hub.allow:
                    return True
            if not th.is_alive():
                return False
            _t.sleep(0.001)
        raise RuntimeError("LiveRunner khong quay lai cho sau mot vong")

    def drive(self, rounds):
        try:
            for _ in range(int(rounds)):
                if not self.step_one():
                    break
        finally:
            self.stop()

    def restore(self):
        self.stop()
        self.rl.SensorHub = self.old_hub_cls


def install_fakes(rec):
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


class RecMgr(AC.AquaManager):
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


def base_cfg():
    return {
        "mode": 4,
        "mode_index": 0,
        "brightness": 80,
        "standby_wallpaper": False,
        "pid": LCD_PID,
        "ui_theme": "system",
        "ui_skin": "rog",
        "ui_scale": 100,
        "image": {"path": "", "fit": "cover", "rotate": 0, "quality": 90, "slot": 0},
        "live": {"source": "lhm", "cpu_interval": 1.0, "ram_interval": 10.0,
                 "theme": 0, "interval": 1.0, "rows": []},
        "turzx": {
            "enabled": True, "brightness": 80, "rotate": 0, "fps": 2, "quota_state": "",
            "layouts": {"l1": {"name": "A", "orient": "landscape",
                               "background": {"type": "color", "value": "#000000"},
                               "widgets": []}},
            "active": "l1",
        },
        "water": {"source": "auto", "alarm_temp": 45.0, "alarm_pressure_mbar": -250.0},
        "ssd": {"alert_on": False, "alert_c": 70.0, "sel": ""},
    }


def deep_merge(dst, src):
    for k, v in src.items():
        if isinstance(v, dict) and isinstance(dst.get(k), dict):
            deep_merge(dst[k], v)
        else:
            dst[k] = copy.deepcopy(v)
    return dst


def dev_lcd(scripts=None, open_err=None, present=True):
    if not present:
        return None
    return {
        "bus": "hid", "path": "fake-lcd", "vid": LCD_VID, "pid": LCD_PID,
        "interface_number": 1, "usage_page": 0, "usage": 0,
        "product": "ROG LCD", "serial": "FAKE-LCD", "kind": "mb-lcd",
        "open_err": open_err, "scripts": scripts or {},
    }


def dev_d5(scripts=None, open_err=None, report=None, present=True):
    if not present:
        return None
    rep = RDA.make_d5_report() if report is None else report
    return {
        "bus": "hid", "path": "fake-d5", "vid": AC.VID, "pid": AC.D5_PID,
        "interface_number": 1, "usage_page": AC.USAGE_PAGE, "usage": 0,
        "product": "D5 NEXT", "serial": "FAKE-D5", "kind": "d5next",
        "open_err": open_err, "report": bytes(rep).hex(), "scripts": scripts or {},
    }


def dev_leak(scripts=None, open_err=None, report=None, present=True):
    if not present:
        return None
    rep = RDA.make_leak_report() if report is None else report
    return {
        "bus": "hid", "path": "fake-leak", "vid": AC.VID, "pid": AC.LEAK_PID,
        "interface_number": 1, "usage_page": AC.USAGE_PAGE, "usage": 0,
        "product": "LEAKSHIELD", "serial": "FAKE-LEAK", "kind": "leakshield",
        "open_err": open_err, "report": bytes(rep).hex(), "scripts": scripts or {},
    }


def ack_pkt(idx3):
    b = bytearray(65)
    b[0] = 0xEE
    b[1] = 0x13
    b[2] = 0x00
    b[3] = idx3
    return bytes(b).hex()


def lcd_delete_reads(n):
    out = []
    for _ in range(n):
        out.append({"bytes": ""})
        out.append({"bytes": ack_pkt(0x03)})
    return out


def compact_devices(specs):
    out = []
    for d in specs:
        if d is None:
            continue
        out.append({k: d.get(k) for k in
                    ("bus", "path", "vid", "pid", "interface_number", "interface",
                     "usage_page", "usage", "product", "serial", "kind", "open_err")})
    return out


def run_case(scen, case_index):
    base = os.path.join(ROOT, BASE_DIR, str(SEED), f"c{case_index:03d}")
    shutil.rmtree(base, ignore_errors=True)
    appdata = os.path.join(base, "appdata")
    cfg_dir = os.path.join(appdata, "RogLcdStudio")
    thumbs = os.path.join(cfg_dir, "thumbs")
    backup_dir = os.path.join(cfg_dir, "aqua_backup")
    os.makedirs(thumbs, exist_ok=True)
    os.makedirs(backup_dir, exist_ok=True)
    os.environ["APPDATA"] = appdata
    os.environ["LOCALAPPDATA"] = appdata
    with open(os.path.join(cfg_dir, "config.json"), "w", encoding="utf-8") as fh:
        json.dump(scen["cfg"], fh, ensure_ascii=False)
    for s in scen.get("thumbs", []):
        with open(os.path.join(thumbs, f"slot_{int(s)}.png"), "wb") as fh:
            fh.write(f"PNG-SLOT-{int(s)}".encode())
    clock = FakeClock(scen["clock"]["wall"], scen["clock"]["mono"])
    for name, info in (scen.get("aqua_backups") or {}).items():
        fname = AC.BACKUP_NAME[name]
        path = os.path.join(backup_dir, fname)
        data = bytes.fromhex(info["data"])
        with open(path, "wb") as fh:
            fh.write(data)
        t = float(info.get("mtime", clock.wall))
        os.utime(path, (t, t))
    rec = Rec(scen, clock)
    install_fakes(rec)

    old_rl_time = RL.time
    old_d5_time = AD5.time
    old_leak_time = ALK.time
    old_start_rig = API.AstryxController._start_rig_detect
    RL.time = clock
    tmod = FakeTimeModule(clock)
    AD5.time = tmod
    ALK.time = tmod
    AD5._shared = None
    ALK._shared = None
    API.AstryxController._start_rig_detect = lambda self: None
    try:
        ctrl = API.AstryxController()
        ctrl._aqua_mgr_inst = RecMgr(
            clock,
            log=ctrl._log,
            hid=sys.modules["hid"],
            sleep=clock.sleep,
            clock=clock.monotonic,
            config_dir=cfg_dir,
        )
        ctrl._aqua_proc_refresh = lambda: None
        ctrl._aqua_proc_val = False
        ctrl._aqua_proc_ts = 0.0
        ctrl._aqua_proc_busy = False
        ctrl.pick_file = lambda *a, **k: scen.get("picker")
        if "sensors" in scen:
            data = copy.deepcopy(scen["sensors"])

            class FakeHub:
                def read(self):
                    return copy.deepcopy(data)
                lhm = None

            ctrl._get_hub = lambda: FakeHub()
        api = API.AstryxJsApi(ctrl)
        manual_live = ManualLiveRunner(RL, ctrl.live_runner)
        rounds = int(scen.get("rounds", 0))
        outs = []
        for call in scen.get("calls", []):
            fn = call["fn"]
            args = copy.deepcopy(call.get("args", []))
            try:
                r = getattr(api, fn)(*args)
                outs.append({"fn": fn, "out": r})
            except Exception as exc:  # noqa: BLE001
                outs.append({"fn": fn, "err": type(exc).__name__, "msg": str(exc)})
            manual_live.drive(rounds)
        applied = copy.deepcopy(ctrl.applied)
        saved = None
        saved_path = os.path.join(cfg_dir, "config.json")
        if os.path.isfile(saved_path):
            try:
                with open(saved_path, "r", encoding="utf-8") as fh:
                    saved = json.load(fh)
            except Exception:
                saved = None
        return {
            "out": outs,
            "applied": applied,
            "saved": saved,
            "ops": rec.hid_ops,
            "bulk_ops": rec.bulk_ops,
        }
    finally:
        try:
            manual_live.restore()
        except Exception:
            pass
        RL.time = old_rl_time
        AD5.time = old_d5_time
        ALK.time = old_leak_time
        API.AstryxController._start_rig_detect = old_start_rig
        AD5._shared = None
        ALK._shared = None


def compact_scenario(scen):
    out = {
        "cfg": copy.deepcopy(scen["cfg"]),
        "clock": copy.deepcopy(scen["clock"]),
        "devices": compact_devices(scen.get("devices", [])),
        "calls": copy.deepcopy(scen.get("calls", [])),
        "rounds": int(scen.get("rounds", 0)),
    }
    for k in ("thumbs", "aqua_backups", "picker", "sensors"):
        if k in scen:
            out[k] = copy.deepcopy(scen[k])
    return out


def s_lcd_apply(mode, idx, br, standby=False, live=None):
    args = [{"mode": mode, "mode_index": idx, "brightness": br,
             "standby_wallpaper": standby}]
    if live is not None:
        args[0]["live"] = live
    return {"fn": "mb_lcd_apply", "args": args}


def build_fixed():
    cases = []

    def add(name, calls, cfg=None, devices=None, thumbs=None, backups=None, picker=None,
            rounds=0):
        c = base_cfg()
        if cfg:
            deep_merge(c, cfg)
        scen = {
            "name": name,
            "cfg": c,
            "clock": {"wall": NOW, "mono": 0.0},
            "devices": [d for d in (devices or []) if d is not None],
            "calls": calls,
            "rounds": rounds,
        }
        if thumbs is not None:
            scen["thumbs"] = thumbs
        if backups is not None:
            scen["aqua_backups"] = backups
        if picker is not None:
            scen["picker"] = picker
        cases.append(scen)

    # --- Man LCD main ---
    add("lcd_apply_wallpaper",
        [s_lcd_apply(1, 0, 35, True)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 60, "standby_wallpaper": False})
    add("lcd_apply_slot",
        [s_lcd_apply(2, 5, 88, False)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 60})
    add("lcd_apply_off",
        [s_lcd_apply(0, 0, 0, False)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 90})
    add("lcd_apply_missing",
        [s_lcd_apply(1, 2, 40, False)],
        devices=[],
        cfg={"mode": 0, "brightness": 20})
    add("lcd_apply_busy",
        [s_lcd_apply(2, 1, 50, False)],
        devices=[dev_lcd(open_err={"err": "busy", "msg": "Thiết bị đang bị chương trình khác giữ"})],
        cfg={"mode": 4, "brightness": 70})
    add("lcd_apply_live_theme",
        [s_lcd_apply(3, 7, 55, False, {"theme": 2})],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 70})
    add("lcd_apply_hwmon_1round",
        [s_lcd_apply(4, 0, 75, False)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 70, "live": {"rows": []}},
        rounds=1)
    add("lcd_apply_hwmon_2rounds",
        [s_lcd_apply(4, 0, 65, True)],
        devices=[dev_lcd()],
        cfg={"mode": 2, "brightness": 60, "live": {"rows": []}},
        rounds=2)
    add("lcd_apply_hwmon_0rounds",
        [s_lcd_apply(4, 0, 55, False)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 70, "live": {"rows": []}},
        rounds=0)
    add("lcd_apply_hwmon_then_off",
        [s_lcd_apply(4, 0, 70, False),
         s_lcd_apply(0, 0, 20, False)],
        devices=[dev_lcd()],
        cfg={"mode": 4, "brightness": 70, "live": {"rows": []}},
        rounds=1)
    add("lcd_apply_hwmon_missing",
        [s_lcd_apply(4, 0, 70, False)],
        devices=[],
        cfg={"mode": 4, "brightness": 70, "live": {"rows": []}},
        rounds=1)
    add("lcd_delete_slot",
        [{"fn": "mb_lcd_delete_slot", "args": [2]}],
        devices=[dev_lcd(scripts={"read_script": lcd_delete_reads(1)})],
        thumbs=[0, 2])
    add("lcd_delete_slot_missing",
        [{"fn": "mb_lcd_delete_slot", "args": [3]}],
        devices=[], thumbs=[3])
    add("lcd_clear_slots",
        [{"fn": "mb_lcd_clear_slots", "args": []}],
        devices=[dev_lcd(scripts={"read_script": lcd_delete_reads(2)})],
        thumbs=[1, 4])
    add("lcd_clear_slots_empty",
        [{"fn": "mb_lcd_clear_slots", "args": []}],
        devices=[])
    add("lcd_apply_then_delete",
        [s_lcd_apply(2, 2, 66, False),
         {"fn": "mb_lcd_delete_slot", "args": [2]}],
        devices=[dev_lcd(scripts={"read_script": lcd_delete_reads(1)})],
        thumbs=[2, 5])
    add("lcd_upload_missing_path",
        [{"fn": "mb_lcd_upload_image", "args": [{"path": "missing-42.png"}]}],
        devices=[dev_lcd()])

    # --- Aqua Computer ---
    add("aqua_info_missing",
        [{"fn": "aqua_info", "args": [False]}],
        devices=[])
    add("aqua_info_present",
        [{"fn": "aqua_info", "args": [False]}],
        devices=[dev_d5(), dev_leak()])
    add("aqua_info_refresh",
        [{"fn": "aqua_info", "args": [True]}],
        devices=[dev_d5(), dev_leak()])
    add("aqua_info_busy_d5",
        [{"fn": "aqua_info", "args": [False]}],
        devices=[dev_d5(open_err={"err": "busy", "msg": "Thiết bị đang bị chương trình khác giữ"}), dev_leak()])
    add("aqua_set_channel_pump",
        [{"fn": "aqua_set_channel", "args": ["pump", {"mode": "manual", "pct": 55}]}],
        devices=[dev_d5()])
    add("aqua_set_channel_fan",
        [{"fn": "aqua_set_channel", "args": ["fan", {"mode": "manual", "pct": 40}]}],
        devices=[dev_d5()])
    add("aqua_set_channel_curve",
        [{"fn": "aqua_set_channel", "args": ["pump", {"mode": "curve",
                                                      "curve": [[20, 30], [35, 60], [50, 100]]}]}],
        devices=[dev_d5()])
    add("aqua_set_channel_bad",
        [{"fn": "aqua_set_channel", "args": ["bad", {"mode": "manual", "pct": 50}]}],
        devices=[dev_d5()])
    add("aqua_set_channel_bad_pct",
        [{"fn": "aqua_set_channel", "args": ["pump", {"mode": "manual", "pct": 10}]}],
        devices=[dev_d5()])
    add("aqua_set_light_d5",
        [{"fn": "aqua_set_light", "args": ["d5", {"brightness": 60, "on": True}]}],
        devices=[dev_d5()])
    add("aqua_set_light_leak",
        [{"fn": "aqua_set_light", "args": ["leak", {"brightness": 30, "on": False}]}],
        devices=[dev_leak()])
    add("aqua_set_light_empty_patch",
        [{"fn": "aqua_set_light", "args": ["d5", {}]}],
        devices=[dev_d5()])
    add("aqua_set_rgb_d5",
        [{"fn": "aqua_set_rgb", "args": ["d5", "ring",
                                         RDA._rgb("single", device="d5", colors=["#ff0000"])]}],
        devices=[dev_d5()])
    add("aqua_set_rgb_leak",
        [{"fn": "aqua_set_rgb", "args": ["leak", "ring",
                                         RDA._rgb("rainbow", device="leak")]}],
        devices=[dev_leak()])
    add("aqua_set_rgb_bad_zone",
        [{"fn": "aqua_set_rgb", "args": ["leak", "header",
                                         RDA._rgb("rainbow", device="leak")]}],
        devices=[dev_leak()])
    add("aqua_set_channel_send_timeout",
        [{"fn": "aqua_set_channel", "args": ["pump", {"mode": "manual", "pct": 50}]}],
        devices=[dev_d5(scripts={"send_script": [
            {"err": "timeout", "msg": "Hết thời gian chờ thiết bị"}]})])
    add("aqua_set_channel_get_timeout",
        [{"fn": "aqua_set_channel", "args": ["pump", {"mode": "manual", "pct": 50}]}],
        devices=[dev_d5(scripts={"get_script": [
            {"err": "timeout", "msg": "Hết thời gian chờ thiết bị"}] * 5})])
    add("aqua_restore_missing",
        [{"fn": "aqua_restore", "args": ["d5"]}],
        devices=[dev_d5()])
    backup = RDA.make_d5_report(pump_max=60.0)
    add("aqua_restore_d5",
        [{"fn": "aqua_restore", "args": ["d5"]}],
        devices=[dev_d5()],
        backups={"d5": {"data": bytes(backup).hex(), "mtime": NOW}})
    add("aqua_set_then_info",
        [{"fn": "aqua_set_light", "args": ["d5", {"brightness": 77}]},
         {"fn": "aqua_info", "args": [False]}],
        devices=[dev_d5(), dev_leak()])

    # --- TURZX ---
    add("turzx_apply_missing_video",
        [{"fn": "turzx_apply", "args": []}],
        devices=[],
        cfg={"turzx": {
            "layouts": {"l1": {"name": "A", "orient": "landscape",
                               "background": {"type": "video", "value": "khong_co_video.mp4"},
                               "widgets": []}},
            "active": "l1"}})
    add("set_draft_and_theme",
        [{"fn": "set_ui_theme", "args": ["light"]},
         {"fn": "set_ui_skin", "args": ["astral"]},
         {"fn": "mb_lcd_set_draft", "args": [{"mode": 3, "theme": 1}]},
         {"fn": "ui_state", "args": ["home", ""]}],
        devices=[dev_lcd()])
    return cases


def build_random(rng: random.Random, count=40):
    cases = []
    rgb_effects_d5 = ["single", "rainbow", "breathing", "colorswitch"]
    rgb_effects_leak = ["rainbow", "single", "breathing"]
    for idx in range(count):
        kind = rng.choice(["lcd", "lcd_multi", "aqua_info", "aqua_write", "aqua_write", "mixed"])
        lcd = dev_lcd()
        d5 = dev_d5()
        leak = dev_leak()
        devices = []
        calls = []
        thumbs = None
        cfg = {
            "mode": rng.choice([0, 1, 2, 3, 4]),
            "mode_index": rng.randrange(0, 6),
            "brightness": rng.randrange(40, 101),
            "standby_wallpaper": rng.choice([False, True]),
            "live": {"theme": rng.randrange(0, 4), "interval": rng.choice([0.5, 1.0])},
        }
        rounds = rng.randrange(0, 3)
        # Do hien dien / loi mo thiet bi
        lcd_present = rng.random() < 0.8
        if lcd_present and rng.random() < 0.12:
            lcd = dev_lcd(open_err={"err": "busy", "msg": "Thiết bị đang bị chương trình khác giữ"})
        if not lcd_present:
            lcd = None
        d5_present = rng.random() < 0.75
        if d5_present and rng.random() < 0.12:
            d5 = dev_d5(open_err={"err": "busy", "msg": "Thiết bị đang bị chương trình khác giữ"})
        if not d5_present:
            d5 = None
        leak_present = rng.random() < 0.7
        if leak_present and rng.random() < 0.12:
            leak = dev_leak(open_err={"err": "busy", "msg": "Thiết bị đang bị chương trình khác giữ"})
        if not leak_present:
            leak = None

        if kind in ("lcd", "lcd_multi", "mixed"):
            devices.append(lcd)
            if lcd is not None and lcd.get("open_err") is None and kind == "lcd_multi" and rng.random() < 0.6:
                n = rng.randrange(1, 3)
                print_slots = [rng.randrange(0, 8) for _ in range(n)]
                print_slots = sorted(set(print_slots))
                lcd["scripts"] = {"read_script": lcd_delete_reads(len(print_slots))}
                thumbs = sorted(set(print_slots + [rng.randrange(0, 8) for _ in range(rng.randrange(0, 3))]))
                calls.append({"fn": "mb_lcd_delete_slot", "args": [print_slots[0]]})
                if len(print_slots) > 1:
                    calls.append({"fn": "mb_lcd_clear_slots", "args": []})
            else:
                calls.append(s_lcd_apply(
                    rng.choice([0, 1, 2, 3, 4, 4]),
                    rng.randrange(0, 10),
                    rng.randrange(0, 101),
                    rng.choice([False, True]),
                    {"theme": rng.randrange(0, 4)} if rng.random() < 0.35 else None,
                ))
                if rng.random() < 0.25:
                    calls.append({"fn": "mb_lcd_set_draft",
                                  "args": [{"mode": rng.randrange(0, 5),
                                            "theme": rng.randrange(0, 4)}]})
                if rng.random() < 0.2:
                    calls.append({"fn": "mb_lcd_upload_image",
                                  "args": [{"path": f"missing_{idx}.png"}]})

        if kind in ("aqua_info", "mixed"):
            devices.extend([d5, leak])
            calls.append({"fn": "aqua_info", "args": [rng.choice([False, True])]})
        elif kind == "aqua_write":
            choice = rng.choice(["channel", "light", "rgb", "restore", "channel", "light"])
            if choice == "channel":
                devices.append(d5)
                ch = rng.choice(["pump", "fan", "bad"])
                if rng.random() < 0.75:
                    patch = {"mode": "manual", "pct": rng.randrange(15, 101)}
                else:
                    pts = [[20 + i * rng.randrange(2, 6), rng.randrange(20, 101)] for i in range(rng.randrange(2, 5))]
                    patch = {"mode": "curve", "curve": pts}
                calls.append({"fn": "aqua_set_channel", "args": [ch, patch]})
            elif choice == "light":
                dev = rng.choice(["d5", "leak", "bad"])
                devices.append(d5 if dev == "d5" else (leak if dev == "leak" else d5))
                patch = {} if rng.random() < 0.15 else {
                    "brightness": rng.randrange(0, 101),
                    "on": rng.choice([True, False]),
                }
                calls.append({"fn": "aqua_set_light", "args": [dev, patch]})
            elif choice == "rgb":
                dev = rng.choice(["d5", "leak"])
                zone = rng.choice(["ring", "header"] if dev == "d5" else ["ring", "header", "bad"])
                devices.append(d5 if dev == "d5" else leak)
                if rng.random() < 0.85:
                    effects = rgb_effects_d5 if dev == "d5" else rgb_effects_leak
                    eff = rng.choice(effects)
                    if eff == "colorswitch":
                        rgb = RDA._rgb(eff, device=dev, colors=["#ff0000", "#00ff00"],
                                       params={"limit1": rng.randrange(20, 50)})
                    elif eff == "rainbow":
                        rgb = RDA._rgb(eff, device=dev)
                    else:
                        rgb = RDA._rgb(eff, device=dev, colors=["#00ff00"])
                else:
                    rgb = {"effect": "khong_co", "colors": []}
                calls.append({"fn": "aqua_set_rgb", "args": [dev, zone, rgb]})
            else:
                dev = rng.choice(["d5", "leak"])
                devices.append(d5 if dev == "d5" else leak)
                calls.append({"fn": "aqua_restore", "args": [dev]})
            if rng.random() < 0.35:
                devices.extend([d5, leak])
                calls.append({"fn": "aqua_info", "args": [False]})
        if kind == "mixed" and rng.random() < 0.55:
            # them mot lenh aqua write nua (thiet bi khac nhau de moi thiet bi <=1 lan mo)
            dev = rng.choice(["d5", "leak"])
            devices.append(d5 if dev == "d5" else leak)
            if dev == "d5":
                calls.append({"fn": "aqua_set_light",
                              "args": ["d5", {"brightness": rng.randrange(0, 101)}]})
            else:
                calls.append({"fn": "aqua_set_rgb",
                              "args": ["leak", "ring",
                                       RDA._rgb("rainbow", device="leak")]})
        if not calls:
            calls.append({"fn": "aqua_info", "args": [False]})
        # loc None devices, giu thu tu
        scen = {
            "name": f"rand_{idx:02d}_{kind}",
            "cfg": cfg,
            "clock": {"wall": NOW, "mono": 0.0},
            "devices": [d for d in devices if d is not None],
            "calls": calls,
            "rounds": rounds,
        }
        if thumbs is not None:
            scen["thumbs"] = thumbs
        base = base_cfg()
        deep_merge(base, cfg)
        scen["cfg"] = base
        cases.append(scen)
    return cases


def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    cases = build_fixed() + build_random(random.Random(SEED), 40)
    os.makedirs(os.path.join(ROOT, BASE_DIR, str(SEED)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as fh:
        for i, scen in enumerate(cases):
            res = run_case(scen, i)
            line = {
                "name": scen["name"],
                "args": compact_scenario(scen),
                "rounds": int(scen.get("rounds", 0)),
                "out": enc(res["out"]),
                "applied": enc(res["applied"]),
                "saved": enc(res["saved"]),
                "ops": enc(res["ops"]),
                "bulk_ops": enc(res["bulk_ops"]),
            }
            fh.write(json.dumps(line, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(cases)} ca, seed={SEED}")


if __name__ == "__main__":
    main()
