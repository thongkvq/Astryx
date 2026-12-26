#!/usr/bin/env python3
"""Ghi hanh vi quat/bom chinh (`fan_mb.py`) cho parity Rust (task 49).

Moi dong JSONL la mot kich ban:
  {"fn":"fan.case","args":[scenario],"out":{"writes":[...],"logs":[...],"results":[...]}}

- `fn`: luon `"fan.case"`.
- `args[0]`: spec kich ban gom `name`, `monotonic` (dong ho gia bat dau),
  `channels`, `config`, `temps`, `water_alarm`, `open_failures`, `fail_writes`,
  `ops`.
- `out.writes`: cac lan ghi phan cung that theo thu tu:
  `{"op":"set_pwm","idx":<int>,"pct":<float>}` hoac `{"op":"set_bios","idx":<int>}`
  (djac biet: chi ghi khi khong bi loi gia lap).
- `out.logs`: chuoi log qua callback, dung thu tu.
- `out.results`: ket qua tung thao tac (`op`, `ok`, voi ctrl_open/redetect co
  `value`/`error`).

Kich ban chay lop THAT `fan_mb.FanController` / `fan_mb.FanRunner`:
- thay `sensor_lhm.get_motherboard` bang SuperIO gia + khoa gia; `FanController.open`
  van la code that.
- thay `fan_mb.time` bang dong ho gia; thread cua `redetect`/`identify` chay dong bo
  qua `FakeThread` (bat `LoopBreak` de `_run` dung sau N vong).
- `FanRunner._stop`/`_wake` la Event gia; `_wake.wait` dem so lan cho va nem
  `LoopBreak` sau `n` lan (mo phong mot vong `_run` roi thoat).
- `fail_writes` danh so lan thu SetSoftware/SetDefault toan cuc (ke ca lan bi loi).
- `open_failures` tieu thu dan: moi phan tu la thong bao loi, hoac `"__none__"`
  (get_motherboard tra sio=None).

Cung seed -> cung file JSONL tung byte (TZ=UTC0, khong random ngoai
`random.Random(seed)`; tat ca float huu han, khong NaN/-0.0).
"""
from __future__ import annotations

import argparse
import copy
import json
import math
import os
import random
import sys
import threading as _threading
import time
import types

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except Exception:
    pass

import fan_mb  # noqa: E402

MONO_BASE = 1000.0
WALL_BASE = 1_766_000_000.0
WRITE_ERR = "Lỗi ghi quạt giả lập."
OPEN_NONE = "__none__"
SOURCE_NAMES = ["cpu", "gpu", "ram", "max", "ssd", "water"]
POINT_SETS = [
    [[35, 30], [50, 45], [70, 72], [85, 100]],
    [[20, 20], [40, 40], [60, 70], [90, 100]],
    [[30, 45], [50, 65], [68, 85], [80, 100]],
    [[25, 30], [55, 35], [75, 55], [88, 85]],
]
FAN_NAMES = ["CPU_FAN", "CPU_OPT", "CHA_FAN1", "CHA_FAN2", "CHA_FAN3", "RAD_FAN1", "W_PUMP+1"]


def enc(v):
    if isinstance(v, bool):
        return v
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
    if v is None or isinstance(v, int):
        return v
    if isinstance(v, str):
        return v
    raise TypeError(f"enc: {type(v)!r}")


# --------------------------------------------------------------------------- #
# Fake LHM / SuperIO / dong ho / thread
# --------------------------------------------------------------------------- #
class FakeSchema:
    Fan = "Fan"
    Control = "Control"


class FakeTime:
    def __init__(self, mono=MONO_BASE):
        self.mono = float(mono)
        self.wall = WALL_BASE

    def monotonic(self):
        return self.mono

    def time(self):
        return self.wall

    def sleep(self, d):
        d = float(d)
        self.mono += d
        self.wall += d


class Rec:
    def __init__(self, spec):
        self.spec = spec
        self.writes = []
        self.logs = []
        self.attempts = 0
        self.fail_writes = set(int(x) for x in spec.get("fail_writes", []))
        self.open_failures = list(spec.get("open_failures", []))
        self.sio = FakeSio(spec, self)
        self.log = self.logs.append

    def attempt(self):
        i = self.attempts
        self.attempts += 1
        return i


class FakeControl:
    def __init__(self, rec, idx, mode):
        self.rec = rec
        self.idx = idx
        self.ControlMode = mode
        self.Value = 0.0

    def SetSoftware(self, val):
        rec = self.rec
        i = rec.attempt()
        if i in rec.fail_writes:
            raise RuntimeError(WRITE_ERR)
        val = float(val)
        self.Value = val
        rec.writes.append({"op": "set_pwm", "idx": self.idx, "pct": val})

    def SetDefault(self):
        rec = self.rec
        i = rec.attempt()
        if i in rec.fail_writes:
            raise RuntimeError(WRITE_ERR)
        self.ControlMode = "Default"
        rec.writes.append({"op": "set_bios", "idx": self.idx})


class FakeSensor:
    def __init__(self, stype, index, name, value, control=None):
        self.SensorType = stype
        self.Index = index
        self.Name = name
        self.Value = value
        self.Control = control


class FakeSio:
    def __init__(self, spec, rec):
        self.Name = spec.get("sio_name", "NCT6701D")
        self.Sensors = []
        self._ctrl_sensors = []
        for ch in sorted(spec["channels"], key=lambda c: int(c["idx"])):
            idx = int(ch["idx"])
            name = ch["name"]
            self.Sensors.append(
                FakeSensor(FakeSchema.Fan, idx, name, float(ch.get("rpm", 0.0)))
            )
            if ch.get("has_ctrl", True):
                ctrl = FakeControl(rec, idx, ch.get("mode", "Software"))
                ctrl.Value = float(ch.get("pwm", 0.0))
                sens = FakeSensor(
                    FakeSchema.Control, idx, name, ctrl.Value, ctrl
                )
                self.Sensors.append(sens)
                self._ctrl_sensors.append((sens, ctrl))

    def Update(self):
        # LHM Update doc lai gia tri Control.Value vao sensor.Value.
        for sens, ctrl in self._ctrl_sensors:
            sens.Value = ctrl.Value


class LoopBreak(Exception):
    pass


class FakeThread:
    """Thread dong bo: start() chay target ngay; bat LoopBreak nhu thread that."""

    def __init__(self, target=None, daemon=None, name=None, args=(), kwargs=None):
        self.target = target
        self.daemon = daemon
        self.name = name
        self.args = args
        self.kwargs = kwargs or {}
        self.alive = False
        self.exc = None

    def start(self):
        self.alive = True
        try:
            if self.target is not None:
                self.target(*self.args, **self.kwargs)
        except LoopBreak:
            pass
        except Exception as e:  # noqa: BLE001 - giong thread that (khong lam dut script)
            self.exc = e
        finally:
            self.alive = False

    def is_alive(self):
        return self.alive

    def join(self, timeout=None):
        return None


class ThreadShim:
    Event = _threading.Event
    Lock = _threading.Lock
    Thread = FakeThread

    @staticmethod
    def current_thread():
        return _threading.current_thread()


fan_mb.threading = ThreadShim


class FakeStop:
    def __init__(self):
        self.v = False

    def is_set(self):
        return self.v

    def set(self):
        self.v = True

    def clear(self):
        self.v = False


class FakeWake:
    """Event gia cho `_wake`: dem so lan cho, sau `stop_after` lan thi nem LoopBreak."""

    def __init__(self, stop_after=1):
        self.flag = False
        self.waits = 0
        self.stop_after = max(1, int(stop_after))

    def clear(self):
        self.flag = False

    def set(self):
        self.flag = True

    def is_set(self):
        return self.flag

    def wait(self, timeout=None):
        if self.flag:
            self.flag = False
            return True
        self.waits += 1
        if self.waits >= self.stop_after:
            raise LoopBreak()
        return False


# --------------------------------------------------------------------------- #
# Chay mot kich ban
# --------------------------------------------------------------------------- #
def run_case(scen):
    rec = Rec(scen)
    fake_time = FakeTime(scen.get("monotonic", MONO_BASE))
    fan_mb.time = fake_time

    mod = types.ModuleType("sensor_lhm")

    def get_motherboard(log=None, reprobe=False):
        if rec.open_failures:
            item = rec.open_failures.pop(0)
            if item == OPEN_NONE:
                return object(), None, FakeSchema, _threading.Lock()
            raise RuntimeError(item)
        return object(), rec.sio, FakeSchema, _threading.Lock()

    mod.get_motherboard = get_motherboard
    sys.modules["sensor_lhm"] = mod

    state = {
        "cfg": copy.deepcopy(scen["config"]),
        "temps": copy.deepcopy(scen.get("temps", {})),
        "alarm": bool(scen.get("water_alarm", False)),
    }

    ctrl = fan_mb.FanController(log=rec.log)

    def cfg_get():
        return copy.deepcopy(state["cfg"])

    def read_temps():
        return copy.deepcopy(state["temps"])

    def water_alarm():
        return bool(state["alarm"])

    def on_sample(snap, temps, targets):
        return None

    runner = fan_mb.FanRunner(
        ctrl, cfg_get, read_temps, log=rec.log,
        on_sample=on_sample, water_alarm=water_alarm,
    )
    runner._stop = FakeStop()
    runner._wake = FakeWake(1)
    results = []

    for op in scen["ops"]:
        name = op["op"]
        if name == "set":
            if "config" in op:
                state["cfg"] = copy.deepcopy(op["config"])
            if "temps" in op:
                state["temps"] = copy.deepcopy(op["temps"])
            if "water_alarm" in op:
                state["alarm"] = bool(op["water_alarm"])
            results.append({"op": "set", "ok": True})
        elif name == "advance":
            d = float(op["secs"])
            fake_time.mono += d
            fake_time.wall += d
            results.append({"op": "advance", "ok": True})
        elif name == "push_open_failures":
            rec.open_failures.extend(op.get("failures", []))
            results.append({"op": "push_open_failures", "ok": True})
        elif name == "apply_now":
            runner.apply_now()
            results.append({"op": "apply_now", "ok": True})
        elif name == "run":
            n = int(op.get("n", 1))
            runner._stop = FakeStop()
            runner._wake = FakeWake(n)
            try:
                runner._run()
            except LoopBreak:
                pass
            results.append({"op": "run", "ok": True})
        elif name == "identify":
            runner._wake = FakeWake(1)
            runner.identify(
                int(op["idx"]), int(op.get("pct", 75)), float(op.get("secs", 3.0))
            )
            results.append({"op": "identify", "ok": True})
        elif name == "redetect":
            runner._wake = FakeWake(1)
            before = len(rec.logs)
            runner.redetect()
            new_logs = rec.logs[before:]
            if new_logs and new_logs[0].startswith("Fan main: phát hiện "):
                cnt = max(len(ctrl._fans), len(ctrl._ctrls))
                results.append({
                    "op": "redetect", "ok": True,
                    "value": [ctrl.chip_name, cnt],
                })
            else:
                results.append({
                    "op": "redetect", "ok": False,
                    "error": ctrl.error or "",
                })
        elif name == "restore_all_bios":
            runner.restore_all_bios()
            results.append({"op": "restore_all_bios", "ok": True})
        elif name == "stop":
            runner.stop(restore_bios=bool(op.get("restore", True)))
            results.append({"op": "stop", "ok": True})
        elif name == "ctrl_open":
            try:
                v = ctrl.open(reprobe=bool(op.get("reprobe", False)))
                results.append({
                    "op": "ctrl_open", "ok": True, "value": [v[0], v[1]],
                })
            except Exception as e:  # noqa: BLE001
                results.append({
                    "op": "ctrl_open", "ok": False,
                    "error": ctrl.error or str(e),
                })
        elif name == "ctrl_close":
            try:
                ctrl.close(restore_bios=bool(op.get("restore", True)))
                results.append({"op": "ctrl_close", "ok": True})
            except Exception as e:  # noqa: BLE001
                results.append({
                    "op": "ctrl_close", "ok": False, "error": str(e),
                })
        elif name == "ctrl_restore":
            try:
                ctrl.restore_all_bios(
                    only_touched=bool(op.get("only_touched", False))
                )
                results.append({"op": "ctrl_restore", "ok": True})
            except Exception as e:  # noqa: BLE001
                results.append({
                    "op": "ctrl_restore", "ok": False, "error": str(e),
                })
        else:
            raise ValueError(f"op la: {name}")
    return {
        "writes": enc(rec.writes),
        "logs": enc(rec.logs),
        "results": enc(results),
    }


# --------------------------------------------------------------------------- #
# Sinh kich ban
# --------------------------------------------------------------------------- #
def channel(idx, name=None, rpm=1000.0, pwm=30.0, has_ctrl=True, mode="Software"):
    return {
        "idx": int(idx),
        "name": name or FAN_NAMES[idx % len(FAN_NAMES)],
        "rpm": float(rpm),
        "pwm": float(pwm),
        "has_ctrl": bool(has_ctrl),
        "mode": mode,
    }


def base_channels(n=3):
    return [
        channel(0, "CPU_FAN", 950.0, 35.0),
        channel(1, "CHA_FAN1", 820.0, 45.0),
        channel(2, "W_PUMP+1", 2500.0, 60.0),
    ][:n]


def fixed_entry(value, pump=False, min_pct=30):
    return {"mode": "fixed", "fixed": int(value), "pump": bool(pump), "min_pct": int(min_pct)}


def curve_entry(source, points=None, hyst=3.0, pump=False, min_pct=30):
    return {
        "mode": "curve",
        "source": source,
        "points": copy.deepcopy(points or POINT_SETS[0]),
        "hyst": float(hyst),
        "pump": bool(pump),
        "min_pct": int(min_pct),
    }


def cfg_of(entries):
    return {
        "sel": "0",
        "hide_zero": True,
        "restore_on_exit": True,
        "channels": {str(i): copy.deepcopy(e) for i, e in enumerate(entries)},
    }


def scen(name, channels, cfg, temps, ops, alarm=False, open_failures=None,
         fail_writes=None, monotonic=MONO_BASE):
    return {
        "name": name,
        "monotonic": float(monotonic),
        "sio_name": "NCT6701D",
        "channels": copy.deepcopy(channels),
        "config": copy.deepcopy(cfg),
        "temps": copy.deepcopy(temps),
        "water_alarm": bool(alarm),
        "open_failures": list(open_failures or []),
        "fail_writes": list(fail_writes or []),
        "ops": copy.deepcopy(ops),
    }


def fixed_scenarios():
    out = []
    ch2 = base_channels(2)
    ch3 = base_channels(3)

    # --- che do fixed / curve / bios trong cung vong
    out.append(scen(
        "fixed_fixed_curve_bios_mix", ch3,
        cfg_of([fixed_entry(55), curve_entry("cpu"), {"mode": "bios"}]),
        {"cpu": 60.0},
        [{"op": "run", "n": 2}, {"op": "stop", "restore": False}],
    ))

    # --- curve tung nguon
    for src, temps in [
        ("cpu", {"cpu": 60.0}),
        ("gpu", {"gpu": 70.0}),
        ("ram", {"ram": 52.0}),
        ("max", {"cpu": 42.0, "gpu": 81.0}),
        ("ssd", {"ssd": 58.0}),
        ("water", {"water": 50.0}),
    ]:
        t1 = copy.deepcopy(temps)
        k = next(iter(t1))
        t2 = copy.deepcopy(temps)
        t2[k] = t1[k] - 15.0
        t3 = copy.deepcopy(t2)
        t3[k] = t2[k] + 20.0
        out.append(scen(
            f"curve_source_{src}", ch2,
            cfg_of([curve_entry(src), {"mode": "bios"}]),
            t1,
            [
                {"op": "run", "n": 1},
                {"op": "set", "temps": t2},
                {"op": "run", "n": 1},
                {"op": "set", "temps": t3},
                {"op": "run", "n": 1},
                {"op": "stop", "restore": False},
            ],
        ))

    # --- thieu nguon nhiet (curve cpu) -> giu muc cu / 50%
    out.append(scen(
        "missing_temps_cpu_series", ch2,
        cfg_of([curve_entry("cpu"), fixed_entry(40)]),
        {},
        [
            {"op": "run", "n": 2},
            {"op": "set", "temps": {"cpu": 69.0}},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- curve theo nuoc, thieu / co lai / mat nuoc
    out.append(scen(
        "water_missing_and_return_logs", ch2,
        cfg_of([curve_entry("water"), fixed_entry(35)]),
        {},
        [
            {"op": "run", "n": 2},
            {"op": "set", "temps": {"water": 55.0}},
            {"op": "run", "n": 1},
            {"op": "set", "temps": {}},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- san bom (pump floor) cho fixed va curve
    out.append(scen(
        "pump_floor_fixed_curve", ch2,
        cfg_of([
            fixed_entry(10, pump=True, min_pct=30),
            curve_entry("cpu", [[30, 20], [60, 50], [80, 90]], pump=True, min_pct=40),
        ]),
        {"cpu": 25.0},
        [
            {"op": "run", "n": 1},
            {"op": "set", "temps": {"cpu": 70.0}},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- canh bao nhiet nuoc -> day 100%
    out.append(scen(
        "water_alarm_100", ch2,
        cfg_of([curve_entry("water"), fixed_entry(45)]),
        {"water": 50.0},
        [
            {"op": "run", "n": 1},
            {"op": "set", "water_alarm": True},
            {"op": "run", "n": 1},
            {"op": "set", "water_alarm": False},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- ghi dinh ky 30s
    out.append(scen(
        "periodic_30s_rewrite", ch2,
        cfg_of([fixed_entry(55), fixed_entry(70)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "advance", "secs": 10.0},
            {"op": "run", "n": 1},
            {"op": "advance", "secs": 21.0},
            {"op": "run", "n": 1},
            {"op": "advance", "secs": 30.0},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- nhan dien kenh fixed va bios
    out.append(scen(
        "identify_fixed_and_bios", ch3,
        cfg_of([fixed_entry(50), {"mode": "bios"}, curve_entry("cpu")]),
        {"cpu": 60.0},
        [
            {"op": "run", "n": 1},
            {"op": "identify", "idx": 0, "pct": 60, "secs": 0.45},
            {"op": "run", "n": 1},
            {"op": "identify", "idx": 1, "pct": 70, "secs": 0.3},
            {"op": "run", "n": 1},
            {"op": "identify", "idx": 2, "pct": 90, "secs": 0.15},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- redetect thanh cong (tu start + mot vong)
    out.append(scen(
        "redetect_ok_autostart", ch2,
        cfg_of([fixed_entry(60), fixed_entry(75)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "advance", "secs": 5.0},
            {"op": "redetect"},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- redetect that bai do loi mo, giu ket noi cu
    out.append(scen(
        "redetect_fail_keeps_old_open", ch2,
        cfg_of([fixed_entry(60), fixed_entry(75)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "push_open_failures", "failures": ["LHM chưa sẵn sàng"]},
            {"op": "redetect"},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- redetect that bai do sio=None
    out.append(scen(
        "redetect_none_closes", ch2,
        cfg_of([fixed_entry(60), fixed_entry(75)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "push_open_failures", "failures": [OPEN_NONE]},
            {"op": "redetect"},
            {"op": "run", "n": 2},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- mo that bai: log o lan 1,5 roi thanh cong
    out.append(scen(
        "open_fail_logs_1_5_then_ok", ch2,
        cfg_of([fixed_entry(55), fixed_entry(65)]),
        {},
        [{"op": "run", "n": 7}, {"op": "stop", "restore": False}],
        open_failures=["LHM chưa sẵn sàng"] * 6,
    ))

    # --- mo that bai mot lan roi thanh cong
    out.append(scen(
        "open_fail_once_then_ok", ch2,
        cfg_of([fixed_entry(55)]),
        {},
        [{"op": "run", "n": 2}, {"op": "stop", "restore": False}],
        open_failures=["SuperIO đang bận"],
    ))

    # --- mo that bai vinh vien: thieu LHM / thieu Administrator
    out.append(scen(
        "open_fatal_missing_lhm", ch2,
        cfg_of([fixed_entry(55)]),
        {},
        [{"op": "run", "n": 2}, {"op": "stop", "restore": False}],
        open_failures=["Chưa có thư viện LHM"],
    ))
    out.append(scen(
        "open_fatal_need_admin", ch2,
        cfg_of([fixed_entry(55)]),
        {},
        [{"op": "run", "n": 2}, {"op": "stop", "restore": False}],
        open_failures=["Cần quyền Administrator để mở SuperIO"],
    ))

    # --- loi ghi: log lan 1 va 10, roi hoi phuc
    out.append(scen(
        "write_errors_1_10_then_recover", ch2,
        cfg_of([fixed_entry(55), fixed_entry(65)]),
        {},
        [{"op": "run", "n": 11}, {"op": "stop", "restore": False}],
        fail_writes=list(range(10)),
    ))

    # --- dung khong tra BIOS / co tra BIOS (touched la prefix 0,1)
    out.append(scen(
        "stop_without_restore", ch2,
        cfg_of([fixed_entry(50), fixed_entry(60)]),
        {},
        [{"op": "run", "n": 1}, {"op": "stop", "restore": False}],
    ))
    out.append(scen(
        "stop_with_restore", ch2,
        cfg_of([fixed_entry(50), fixed_entry(60)]),
        {},
        [{"op": "run", "n": 1}, {"op": "stop", "restore": True}],
    ))

    # --- restore_all_bios cua runner roi chay lai
    out.append(scen(
        "runner_restore_then_run", ch2,
        cfg_of([fixed_entry(50), fixed_entry(60)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "restore_all_bios"},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))

    # --- controller truc tiep: open/close/restore
    ch4 = [channel(0, "CPU_FAN", 900.0, 30.0),
           channel(1, "CHA_FAN1", 700.0, 40.0),
           channel(2, "W_PUMP+1", 2500.0, 60.0, has_ctrl=False),
           channel(3, "RAD_FAN1", 1100.0, 50.0)]
    out.append(scen(
        "ctrl_direct_open_close", ch4,
        cfg_of([fixed_entry(50), fixed_entry(60), fixed_entry(70), fixed_entry(80)]),
        {},
        [
            {"op": "ctrl_open", "reprobe": False},
            {"op": "ctrl_restore", "only_touched": True},
            {"op": "ctrl_close", "restore": False},
            {"op": "ctrl_open", "reprobe": True},
            {"op": "ctrl_restore", "only_touched": False},
            {"op": "ctrl_close", "restore": True},
        ],
    ))
    out.append(scen(
        "ctrl_open_none_error", ch2,
        cfg_of([fixed_entry(50), fixed_entry(60)]),
        {},
        [
            {"op": "ctrl_open", "reprobe": False},
            {"op": "ctrl_close", "restore": False},
        ],
        open_failures=[OPEN_NONE],
    ))

    # --- apply_now truoc vong
    out.append(scen(
        "apply_now_rewrites", ch2,
        cfg_of([fixed_entry(50), fixed_entry(60)]),
        {},
        [
            {"op": "run", "n": 1},
            {"op": "set", "config": cfg_of([fixed_entry(80), fixed_entry(60)])},
            {"op": "run", "n": 1},
            {"op": "apply_now"},
            {"op": "run", "n": 1},
            {"op": "stop", "restore": False},
        ],
    ))
    return out


def gen_temps(rng):
    temps = {}
    for src in ["cpu", "gpu", "ram", "ssd", "water"]:
        r = rng.random()
        if r < 0.65:
            temps[src] = float(rng.randint(20, 95))
        elif r < 0.8:
            temps[src] = None
    if rng.random() < 0.15:
        temps = {}
    return temps


def gen_random(rng, num):
    out = []
    for i in range(num):
        n = rng.randint(2, 7)
        channels = []
        for idx in range(n):
            channels.append(channel(
                idx,
                FAN_NAMES[idx % len(FAN_NAMES)],
                float(rng.randint(0, 2500)),
                float(rng.randint(0, 100)),
                has_ctrl=(idx == 0) or (rng.random() < 0.85),
                mode=rng.choice(["Software", "Automatic"]),
            ))
        entries = []
        for ch in channels:
            mode = rng.choices(["bios", "fixed", "curve"], weights=[0.2, 0.35, 0.45])[0]
            if mode == "bios":
                entries.append({"mode": "bios"})
            elif mode == "fixed":
                entries.append(fixed_entry(
                    rng.choice([0, 10, 25, 33, 50, 66, 75, 90, 100, rng.randint(0, 100)]),
                    pump=rng.random() < 0.3,
                    min_pct=rng.choice([10, 20, 30, 40, 50, 60]),
                ))
            else:
                entries.append(curve_entry(
                    rng.choice(SOURCE_NAMES),
                    points=rng.choice(POINT_SETS),
                    hyst=rng.choice([1.0, 2.5, 3.0, 5.0, 8.0]),
                    pump=rng.random() < 0.25,
                    min_pct=rng.choice([10, 20, 30, 40, 50, 60]),
                ))
        cfg = cfg_of(entries)
        temps = gen_temps(rng)
        alarm = rng.random() < 0.25
        fail_prefix = rng.choice([0, 0, 0, 1, 2, 3])
        fail_writes = list(range(fail_prefix))
        open_failures = []
        fatal = False
        r = rng.random()
        if r < 0.15:
            open_failures = ["LHM chưa sẵn sàng"]
        elif r < 0.20:
            open_failures = [rng.choice(["Chưa có thư viện LHM", "Cần quyền Administrator"])]
            fatal = True
        monotonic = rng.choice([1000.0, 1030.0, 2000.0, float(rng.randint(100, 2000))])
        ops = []
        if fatal:
            ops.append({"op": "run", "n": 1})
            ops.append({"op": "stop", "restore": False})
        else:
            first_n = len(open_failures) + fail_prefix + 2
            ops.append({"op": "run", "n": first_n})
            if rng.random() < 0.5:
                ops.append({"op": "apply_now"})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.7:
                ops.append({"op": "set", "temps": gen_temps(rng)})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.6:
                ops.append({"op": "advance", "secs": rng.choice([1.0, 5.0, 15.0, 29.0, 31.0, 61.0])})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.3:
                idx = rng.choice(channels)["idx"]
                ops.append({
                    "op": "identify",
                    "idx": idx,
                    "pct": rng.choice([30, 50, 70, 90]),
                    "secs": rng.choice([0.3, 0.45, 0.6, 0.9]),
                })
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.25:
                ops.append({"op": "restore_all_bios"})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.4:
                newcfg = copy.deepcopy(cfg)
                idx = rng.choice(channels)["idx"]
                key = str(idx)
                entry = copy.deepcopy(newcfg["channels"][key])
                mode = rng.choice(["bios", "fixed", "curve"])
                entry["mode"] = mode
                if mode == "fixed":
                    entry["fixed"] = rng.randint(0, 100)
                    entry["pump"] = rng.random() < 0.3
                    entry["min_pct"] = rng.choice([10, 20, 30, 40, 50, 60])
                elif mode == "curve":
                    entry["source"] = rng.choice(SOURCE_NAMES)
                    entry["points"] = copy.deepcopy(rng.choice(POINT_SETS))
                    entry["hyst"] = rng.choice([1.0, 2.5, 3.0, 5.0, 8.0])
                    entry["pump"] = rng.random() < 0.3
                    entry["min_pct"] = rng.choice([10, 20, 30, 40, 50, 60])
                newcfg["channels"][key] = entry
                ops.append({"op": "set", "config": newcfg})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.3:
                ops.append({"op": "set", "water_alarm": rng.random() < 0.5})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.3:
                ops.append({"op": "advance", "secs": rng.choice([2.0, 31.0, 45.0])})
                ops.append({"op": "run", "n": 1})
            if rng.random() < 0.22:
                ops.append({"op": "redetect"})
                ops.append({"op": "stop", "restore": False})
            elif rng.random() < 0.8:
                ops.append({"op": "stop", "restore": False})
        out.append(scen(
            f"random_{i:02d}", channels, cfg, temps, ops,
            alarm=alarm, open_failures=open_failures,
            fail_writes=fail_writes, monotonic=monotonic,
        ))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", default="parity/dev_fan.jsonl")
    args = ap.parse_args()
    rng = random.Random(args.seed)
    scenarios = fixed_scenarios()
    scenarios.extend(gen_random(rng, 60))
    lines = []
    for s in scenarios:
        out = run_case(s)
        lines.append({"fn": "fan.case", "args": [enc(s)], "out": out})
    out_path = args.out
    parent = os.path.dirname(os.path.abspath(out_path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
        for rec in lines:
            fh.write(json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"dev_fan: {len(lines)} lines -> {out_path}")


if __name__ == "__main__":
    main()
