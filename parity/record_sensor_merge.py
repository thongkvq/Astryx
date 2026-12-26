#!/usr/bin/env python3
"""Ghi mau parity cho buoc gop cam bien: rog_lcd.SensorHub.read.

Chay that rog_lcd.SensorHub.read voi nguon gia (BasicSensors/psutil, HWiNFO
shared memory + registry VSB, LHM sidecar, LEAKSHIELD, D5 NEXT, fps) roi ghi
JSONL. Moi dong:
  {"fn":"sensor_merge.merge","args":[<raw>],"out":<ket qua>}
(hoac "err":"TenLoi" neu Python nem loi).

<raw> la hop dong co dinh gom cac khoa:
  source (auto|lhm|basic|hwinfo|gia tri khac), water_source, ps, nv,
  hw (bytes vung shared HWiNFO hoac null), reg (list dong registry hoac null),
  lhm (dict sidecar hoac null), leak, d5, fps.

Cach goi: python3 parity/record_sensor_merge.py --seed N --out parity/sensor_merge.jsonl
Cung seed -> cung file tung byte. Bytes ghi {"$b": hex}, NaN/inf ghi {"$f": ...}.
"""
from __future__ import annotations

import argparse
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

os.environ["TZ"] = "UTC"
try:
    time.tzset()
except AttributeError:
    pass

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
for _p in (HERE, ROOT):
    if _p not in sys.path:
        sys.path.insert(0, _p)

import aqua_d5next  # noqa: E402
import aqua_leakshield  # noqa: E402
import fps_pm  # noqa: E402
import hwinfo_vsb  # noqa: E402
import record_hub  # noqa: E402
import rog_lcd  # noqa: E402

NAN = float("nan")
INF = float("inf")
NINF = float("-inf")
FN = "sensor_merge.merge"

# ============================================================ ORACLE ========


def _basic_sensors(ps, nv):
    """BasicSensors.__new__ voi ps/nv gia; khong goi __init__ (psutil/nvml that)."""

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
    return bs


def _decode_hw(buf):
    """Doc shared memory HWiNFO that bang kernel32 gia, buffer vua du."""
    if not buf:
        return {}
    buf = bytes(buf)
    need = rog_lcd.HwinfoSensors.HDR.size
    if len(buf) >= need:
        (sig, _, _, _, s_off, s_size, s_num, r_off, r_size, r_num) = \
            rog_lcd.HwinfoSensors.HDR.unpack_from(buf, 0)
        if sig in (0x53695748, 0x44414544):
            if s_num:
                need = max(need, s_off + (s_num - 1) * s_size
                           + rog_lcd.HwinfoSensors.SN.size)
            if r_num:
                need = max(need, r_off + (r_num - 1) * r_size
                           + rog_lcd.HwinfoSensors.RD.size)
    if need > 8 * 1024 * 1024:
        raise ValueError("vung shared qua lon")
    size = max(need, len(buf)) + 1024
    big = ctypes.create_string_buffer(size)
    ctypes.memmove(big, buf, min(len(buf), size))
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

    hw = rog_lcd.HwinfoSensors.__new__(rog_lcd.HwinfoSensors)
    hw.k = K()
    hw.ok = False
    with record_hub.platform("win32"):
        return hw.read()


class _HwReader:
    def __init__(self, buf):
        self.buf = buf

    def read(self):
        return _decode_hw(self.buf)


class _LhmReader:
    def __init__(self, vals):
        self.vals = vals

    def read(self):
        return self.vals


def _oracle(raw):
    src = raw.get("source")
    hub = rog_lcd.SensorHub.__new__(rog_lcd.SensorHub)
    hub.source = src
    hub.log = lambda *a: None
    wsrc = raw.get("water_source")
    hub.water_source = lambda: wsrc
    hub._virtual = rog_lcd.SensorHub._virtual
    hub.basic = (_basic_sensors(raw.get("ps"), raw.get("nv"))
                 if src in ("auto", "basic") else None)
    hub.hw = _HwReader(raw.get("hw")) if src in ("auto", "hwinfo") else None
    lhm = raw.get("lhm")
    hub.lhm = (_LhmReader(lhm)
               if src in ("auto", "lhm") and lhm is not None else None)

    reg = raw.get("reg")

    def read_reg():
        return hwinfo_vsb.rows_to_dict(reg) if reg is not None else {}

    fps = raw.get("fps")
    with record_hub.patch(rog_lcd.hwinfo_vsb, "read", read_reg), \
            record_hub.patch(fps_pm, "current_fps", lambda: fps), \
            record_hub.both_shared(raw.get("leak"), raw.get("d5")):
        return rog_lcd.SensorHub.read(hub)


def run_case(rec, raw):
    arg = copy.deepcopy(raw)
    before = copy.deepcopy(arg)
    try:
        out = _oracle(arg)
    except Exception as e:  # noqa: BLE001
        rec.add(FN, [before], err=type(e).__name__)
    else:
        rec.add(FN, [before], out=out)


# ============================================================ DU LIEU GIA ===


def _mk(source="auto", water_source="auto", ps=None, nv=None, hw=None, reg=None,
        lhm=None, leak=None, d5=None, fps=None):
    return {
        "source": source, "water_source": water_source,
        "ps": ps, "nv": nv, "hw": hw, "reg": reg, "lhm": lhm,
        "leak": leak, "d5": d5, "fps": fps,
    }


PS_OK = {
    "cpu_percent": 12.5,
    "cpu_freq": {"current": 3600.0},
    "vm": {"used": 8 * 2 ** 30, "percent": 42.0,
           "total": 32 * 2 ** 30, "available": 20 * 2 ** 30},
}
NV_OK = {
    "temp": 55.0, "load": 30.0, "power": 120000, "clock": 2100.0,
    "vram_used": 4 * 2 ** 30,
}

LHM_FULL = {
    "CPU / Core (Tctl/Tdie)": [65.5, "°C"],
    "CPU / Core (Tctl)": [60.0, "°C"],
    "CPU / CCDs Max (Tdie)": [70.0, "°C"],
    "CPU / Load": [12.5, "%"],
    "RAM / DIMM 0": [40.0, "°C"],
    "RAM / DIMM 1": [45.5, "°C"],
    "RAM / Load": [30.0, "%"],
    "Nhiệt độ nước": [33.0, "°C"],
    "CPU / Package Power": [65.0, "W"],
    "CPU / Clock": [3600.0, "MHz"],
}
LHM_TCTL = {
    "CPU / Core (Tctl)": [70.0, "°C"],
    "RAM / DIMM 0": [38.0, "°C"],
    "RAM / DIMM 1": [44.0, "°C"],
    "RAM / Load": [20.0, "%"],
}
LHM_TDIE = {
    "CPU / CCDs Max (Tdie)": [72.0, "°C"],
    "RAM / SPD Hub Temperature": [39.0, "°C"],
    "RAM / DIMM 0": [200.0, "°C"],
    "RAM / DIMM 1": [-5.0, "°C"],
}
LHM_EDGE = {
    "CPU / Core (Tctl/Tdie)": [200.0, "°C"],
    "CPU / Core (Tctl)": [65.0, "°C"],
    "RAM / DIMM 0": [0, "°C"],
    "RAM / Load": [0, "%"],
}
LHM_NAN = {
    "CPU / Core (Tctl/Tdie)": [NAN, "°C"],
    "RAM / DIMM 0": [NAN, "°C"],
    "T_Sensor": [NAN, "°C"],
}
LHM_NONE = {"T_Sensor": [None, "°C"], "CPU / Load": [None, "%"]}
LHM_ODD1 = {"T_Sensor": ["33.5"]}
LHM_COMMA = {"T_Sensor": ["33,5", "°C"]}
LHM_SCALAR = {"CPU / Core (Tctl/Tdie)": 65.0, "T_Sensor": 33.5}

LEAK_OK = {
    "pressure_mbar": 1013.0, "pressure_min": 980.0, "pressure_target": 1000.0,
    "pressure_max": 1050.0, "temp1": 31.5, "temp2": 33.0, "pump_rpm": 1800.0,
    "flow_lh": 60.0, "reservoir_ml": 100.0, "filled_ml": 85.0,
}
LEAK_MIX = {
    "pressure_mbar": "1013.5", "pressure_min": None, "pressure_target": "",
    "pressure_max": [], "temp1": 0, "temp2": NAN, "pump_rpm": "1800",
    "flow_lh": "60,5", "reservoir_ml": True, "filled_ml": INF, "extra": 1,
}
D5_OK = {
    "coolant": 34.5,
    "pump": {"rpm": 2400, "pct": 55.0, "watt": 12.5},
    "fan": {"rpm": 800},
    "flow_lh": 58.0,
}
D5_MIX = {
    "coolant": 0,
    "pump": {"rpm": -100, "pct": "55", "watt": None},
    "fan": {"rpm": 0},
    "flow_lh": "58,5",
}

REG_FULL = [
    {"index": 0, "sensor": "Nuvoton", "label": "T_Sensor",
     "value": "33.0 °C", "value_raw": "33.0"},
    {"index": 1, "sensor": "IT87", "label": "T_Sensor",
     "value": "41.5 °C", "value_raw": ""},
    {"index": 2, "sensor": "CPU", "label": "CPU Package",
     "value": "70 °C", "value_raw": "70"},
    {"index": 3, "sensor": "CPU", "label": "CPU (Tctl/Tdie)",
     "value": "64,5 °C", "value_raw": ""},
    {"index": 4, "sensor": "RAM", "label": "DIMM 0 Temperature",
     "value": "40 °C", "value_raw": None},
    {"index": 5, "sensor": "Nhiệt độ", "label": "Nhiệt độ nước",
     "value": "34,5 °C", "value_raw": ""},
    {"index": 6, "sensor": "GPU", "label": "Temp",
     "value": "Không", "value_raw": ""},
    {"index": 7, "sensor": "", "label": "EmptySensor", "value": "50 °C"},
    {"index": 8, "sensor": "Bỏ trống", "label": "", "value": "50 °C"},
    {"index": 9, "sensor": "CPU", "label": "Clock",
     "value": "3600 MHz", "value_raw": "abc"},
    {"index": 10, "sensor": "GPU", "label": "Hot Spot",
     "value": "Không", "value_raw": "41,5"},
]
REG_TWO_TSENSOR = [
    {"index": 0, "sensor": "Nuvoton", "label": "T_Sensor",
     "value": "Không", "value_raw": ""},
    {"index": 1, "sensor": "IT87", "label": "T_Sensor",
     "value": "41.5 °C", "value_raw": "41.5"},
    {"index": 2, "sensor": "Bỏ trống", "label": "T_Sensor",
     "value": "35 °C", "value_raw": ""},
]
REG_VIET = [
    {"index": 0, "sensor": "Nhiệt độ CPU", "label": "Nhiệt độ CPU",
     "value": "65 °C", "value_raw": "65"},
    {"index": 1, "sensor": "Nhiệt độ nước", "label": "Nhiệt độ nước làm mát",
     "value": "34.5 °C", "value_raw": ""},
    {"index": 2, "sensor": "Quạt", "label": "Tốc độ quạt",
     "value": "1200 RPM", "value_raw": "1200"},
    {"index": 3, "sensor": "Áp suất", "label": "Áp suất",
     "value": "1013 mbar", "value_raw": "1013"},
]
REG_WATER_EN = [
    {"index": 0, "sensor": "Nuvoton", "label": "T Sensor",
     "value": "36 °C", "value_raw": ""},
    {"index": 1, "sensor": "Nuvoton", "label": "Water temperature",
     "value": "35,5 °C", "value_raw": ""},
    {"index": 2, "sensor": "Nhiệt", "label": "Nhiệt độ nước làm mát",
     "value": "34,0 °C", "value_raw": ""},
]
REG_MIX = [
    {"index": 0, "sensor": "CPU", "label": "Clock",
     "value": "3600 MHz", "value_raw": "abc"},
    {"index": 1, "sensor": "GPU", "label": "Hot Spot",
     "value": "Không", "value_raw": "41,5"},
    {"index": 2, "sensor": "Số", "label": "Nhiệt độ CPU",
     "value": 31, "value_raw": None},
    {"index": 3, "sensor": "Nhiệt độ", "label": "Nhiệt độ nước",
     "value": "33,5 °C", "value_raw": ""},
    {"index": 4, "sensor": "Quạt", "label": "Tốc độ quạt",
     "value": "1 200 RPM", "value_raw": "1200"},
    {"index": 5, "sensor": "Áp suất", "label": "Áp suất",
     "value": "1013 mbar", "value_raw": "1013.5"},
    {"index": 6, "sensor": "", "label": "Bỏ", "value": "1"},
    {"index": 7, "sensor": "Bỏ", "label": "", "value": "1"},
    {"index": 8, "sensor": "Không giá trị", "label": "Empty",
     "value": "", "value_raw": ""},
]


def _shared_full():
    return record_hub._make_shared(
        sig=0x53695748,
        sensors=[b"CPU", b"DIMM 0", b"RAM", b"Nuvoton", b"IT87"],
        records=[
            (0, b"CPU (Tctl/Tdie)", b"\xb0C", 64.5),
            (0, b"CPU Package", b"\xb0C", 70.0),
            (1, b"Temperature", b"\xb0C", 40.0),
            (1, b"Temperature", b"\xb0C", 42.0),
            (2, b"SPD Hub Temperature", b"\xb0C", 41.0),
            (3, b"T_Sensor", b"\xb0C", 33.0),
            (4, b"T_Sensor", b"\xb0C", 41.5),
            (0, b"Clock", b"MHz", 3600.0),
            (0, b"Load", b"%", 12.5),
        ])


def _shared_dead():
    return record_hub._make_shared(
        sig=0x44414544,
        sensors=[b"CPU", b"RAM"],
        records=[
            (0, b"CPU Package", b"\xb0C", 0.0),
            (1, b"SPD Hub Temperature", b"\xb0C", 150.0),
            (1, b"SPD Hub Temperature", b"\xb0C", NAN),
            (0, b"Water temperature", b"\xb0C", 35.0),
        ])


def _shared_two_tsensor():
    return record_hub._make_shared(
        sig=0x53695748,
        sensors=[b"Nuvoton", b"IT87", b"CPU"],
        records=[
            (0, b"T_Sensor", b"\xb0C", 33.0),
            (1, b"T_Sensor", b"\xb0C", 41.5),
            (2, b"CPU (Tctl/Tdie)", b"\xb0C", NAN),
        ])


def _shared_dup():
    return record_hub._make_shared(
        sig=0x53695748, sensors=[b"CPU"],
        records=[
            (0, b"Temp", b"\xb0C", 50.0),
            (0, b"Temp", b"\xb0C", 60.0),
            (0, b"Temp2", b"%", INF),
        ])


def _shared_bad_sig():
    return record_hub._make_shared(
        sig=0x12345678, sensors=[b"CPU"],
        records=[(0, b"Temp", b"\xb0C", 50.0)])


def _shared_empty_records():
    return record_hub._make_shared(sig=0x53695748, sensors=[], records=[])


def _shared_no_sensor():
    return record_hub._make_shared(
        sig=0x53695748, sensors=[],
        records=[(0, b"Temp", b"\xb0C", 50.0)])


def _shared_nan_zero():
    return record_hub._make_shared(
        sig=0x53695748, sensors=[b"Nuvoton"],
        records=[
            (0, b"T_Sensor", b"\xb0C", NAN),
            (0, b"Temp0", b"\xb0C", 0.0),
        ])


# ============================================================ CA TEST =======


def _base_cases():
    full_hw = _shared_full()
    dead_hw = _shared_dead()
    two_hw = _shared_two_tsensor()
    bad_hw = _shared_bad_sig()
    dup_hw = _shared_dup()
    empty_hw = _shared_empty_records()
    nosens_hw = _shared_no_sensor()
    nan0_hw = _shared_nan_zero()
    cases = [
        # ---- A. auto: gop day du / gating theo source -------------------
        _mk(ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL, lhm=LHM_FULL,
            leak=LEAK_OK, d5=D5_OK, fps=59.94),
        _mk(ps=PS_OK, nv=NV_OK, hw=bad_hw, reg=REG_FULL, lhm=LHM_FULL,
            leak=LEAK_OK, d5=D5_OK, fps=60.0,
            water_source="[HWiNFO-REG] IT87 / T_Sensor"),
        _mk(ps=PS_OK, nv=NV_OK, hw=None, reg=REG_FULL, lhm=LHM_FULL,
            leak=LEAK_OK, d5=D5_OK, fps=None),
        _mk(),
        _mk(hw=None, reg=None, lhm={}, fps=None),
        _mk(source="lhm", ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_VIET,
            lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=30.0),
        _mk(source="basic", ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=144.0),
        _mk(source="hwinfo", ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=75.0),
        _mk(source="", ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=45.0),
        _mk(source=None, ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=LHM_FULL, fps=INF,
            water_source="[Tự đọc] CPU / Load"),
        _mk(source=5, ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=0),
        _mk(source="lhm", ps=PS_OK, nv=NV_OK, hw=full_hw, reg=REG_FULL,
            lhm=None, fps=None),
        # ---- B. BasicSensors: ps/nv rong, 0, NaN, inf, loi --------------
        _mk(source="basic", ps=PS_OK, fps=60.0),
        _mk(source="basic", nv=NV_OK, fps=None),
        _mk(source="basic", fps=30.0),
        _mk(source="basic",
            ps={"cpu_percent": None, "cpu_freq": {"current": None},
                "vm": {"used": 0, "percent": None, "total": 0,
                       "available": 0}},
            nv={"temp": 0, "load": 0, "power": 0, "clock": 0,
                "vram_used": 0},
            fps=0),
        _mk(source="basic",
            ps={"cpu_percent": 0, "cpu_freq": None,
                "vm": {"used": 1, "percent": 0.0, "total": 1,
                       "available": 1}},
            nv={"temp": None, "load": None, "power": 50000, "clock": None,
                "vram_used": None},
            fps=None),
        _mk(ps={"cpu_percent": NAN, "cpu_freq": {"current": INF},
                "vm": {"used": NAN, "percent": NINF, "total": 0,
                       "available": 0}},
            nv={"temp": NAN, "load": NAN, "power": NAN, "clock": INF,
                "vram_used": NAN},
            fps=NAN),
        _mk(source="basic",
            ps={"cpu_percent": 10, "cpu_freq": None, "vm": None}, fps=None),
        _mk(source="basic",
            ps={"cpu_percent": 10, "cpu_freq": None, "vm": {"percent": 50}},
            fps=None),
        _mk(source="basic",
            ps={"cpu_percent": 0, "cpu_freq": {"current": 0},
                "vm": {"used": 2 ** 30, "percent": 100, "total": 2 ** 30,
                       "available": 0}},
            nv={"temp": 100, "load": 100, "power": 0, "clock": 0,
                "vram_used": 2 ** 30},
            fps=1000.0),
        _mk(ps=PS_OK, nv=NV_OK, hw=None, reg=None, lhm=None, leak=LEAK_OK,
            d5=D5_OK, fps=144.0),
        # ---- C. HWiNFO shared memory decode/don vi ----------------------
        _mk(source="hwinfo", hw=dead_hw, reg=REG_FULL, fps=None),
        _mk(source="hwinfo", hw=two_hw, fps=None),
        _mk(source="hwinfo", hw=two_hw, fps=None,
            water_source="[HWiNFO] IT87 / T_Sensor"),
        _mk(source="hwinfo", hw=two_hw, fps=None,
            water_source="[HWiNFO] Không tồn tại / T_Sensor"),
        _mk(source="hwinfo", hw=dup_hw, fps=None),
        _mk(source="hwinfo", hw=dup_hw, fps=None,
            water_source="CPU / Temp2"),
        _mk(source="hwinfo", hw=empty_hw, reg=REG_FULL, fps=None),
        _mk(source="hwinfo", hw=nosens_hw, reg=REG_FULL, fps=None),
        _mk(hw=bad_hw, reg=REG_VIET, fps=None),
        _mk(hw=b"\x00" * 40, reg=REG_FULL, fps=None,
            water_source="[HWiNFO-REG] Nuvoton / T_Sensor"),
        _mk(hw=b"", reg=REG_FULL, fps=None),
        _mk(source="hwinfo", hw=nan0_hw, fps=None),
        _mk(source="hwinfo", hw=nan0_hw, fps=None,
            water_source="Nuvoton / Temp0"),
        _mk(hw=full_hw, fps=0, water_source="[HWiNFO] IT87 / T_Sensor"),
        # ---- D. registry VSB / chon nuoc theo khoa ----------------------
        _mk(source="basic", reg=REG_FULL, fps=None),
        _mk(source="lhm", reg=REG_TWO_TSENSOR, fps=None),
        _mk(source="lhm", reg=REG_TWO_TSENSOR, fps=None,
            water_source="[HWiNFO-REG] Bỏ trống / T_Sensor"),
        _mk(source="lhm", reg=REG_TWO_TSENSOR, fps=None,
            water_source="[HWiNFO-REG] Nuvoton / T_Sensor"),
        _mk(source="lhm", reg=REG_VIET, fps=None),
        _mk(source="lhm", reg=REG_WATER_EN, fps=None),
        _mk(source="lhm", reg=REG_MIX, fps=None),
        _mk(source="lhm", reg=[], fps=None),
        _mk(source="lhm", reg=REG_FULL, fps=None,
            water_source=" [HWiNFO-REG] IT87 / T_Sensor "),
        _mk(source="lhm", reg=REG_FULL, fps=None,
            water_source=" [HWiNFO-REG] Không có / T_Sensor "),
        _mk(source="lhm", reg=REG_FULL, water_source=None, fps=None),
        _mk(source="lhm", reg=REG_FULL, water_source=5, fps=None),
        # ---- E. LHM sidecar: virtual CPU/RAM, nhan tieng Viet -----------
        _mk(source="lhm", lhm=LHM_FULL, fps=None),
        _mk(source="lhm", lhm=LHM_FULL,
            water_source="[Tự đọc] CPU / Core (Tctl/Tdie)", fps=None),
        _mk(source="lhm", lhm=LHM_FULL,
            water_source="[Tự đọc] Nhiệt độ nước", fps=None),
        _mk(source="lhm", lhm=LHM_FULL,
            water_source="  [Tự đọc] Nhiệt độ nước  ", fps=None),
        _mk(source="lhm", lhm=LHM_FULL,
            water_source="[Tự đọc] Không tồn tại", fps=None),
        _mk(source="lhm", lhm=LHM_TCTL, fps=None),
        _mk(source="lhm", lhm=LHM_TDIE, fps=None),
        _mk(source="lhm", lhm=LHM_EDGE, fps=None),
        _mk(source="lhm", lhm=LHM_NAN, fps=None),
        _mk(source="lhm", lhm=LHM_NONE, fps=None),
        _mk(source="lhm", lhm=LHM_ODD1, fps=None),
        _mk(source="lhm", lhm=LHM_COMMA, fps=None),
        _mk(lhm=LHM_SCALAR, fps=None),
        _mk(source="lhm", lhm={"RAM / DIMM 0": [40.0]}, fps=None),
        _mk(source="lhm",
            lhm={"CPU / Core (Tctl/Tdie)": [65.0, "C"],
                 "RAM / DIMM 0": [41.0, "°C"]},
            fps=None),
        # ---- F. LEAKSHIELD / D5 NEXT ------------------------------------
        _mk(source="basic", leak=LEAK_MIX, d5=D5_MIX, fps=None),
        _mk(source="basic", leak=LEAK_OK, fps=None),
        _mk(source="basic", d5=D5_OK, fps=None),
        _mk(source="basic", fps=None),
        _mk(source="basic",
            leak={"pressure_mbar": NAN, "temp1": True, "pump_rpm": "1800.5",
                  "flow_lh": {}, "reservoir_ml": "", "filled_ml": 0},
            d5={"coolant": NAN,
                "pump": {"rpm": INF, "pct": -1, "watt": "12.5"},
                "fan": {"rpm": -0.0}, "flow_lh": 0},
            fps=0),
        _mk(source="basic", leak={}, d5={}, fps=42.0),
        _mk(source="basic", leak={"pressure_mbar": "1013,5"},
            d5={"coolant": "34,5"}, fps=NAN),
        _mk(source="basic", leak={"temp1": INF, "pump_rpm": NINF},
            d5={"pump": None, "fan": {"rpm": "800"}, "coolant": 0}, fps=INF),
        _mk(lhm=LHM_FULL, leak=LEAK_OK, d5=D5_OK, fps=59.94),
        # ---- G. fps dac biet --------------------------------------------
        _mk(source="basic", fps=NAN),
        _mk(source="basic", fps=INF),
        _mk(source="basic", fps=NINF),
    ]
    return cases


def _random_case(r):
    """Mot ca ngau nhien (theo seed) nhung luon dung schema."""
    ps = r.choice([
        None, PS_OK,
        {"cpu_percent": r.choice([0, 12.5, NAN, None]),
         "cpu_freq": r.choice([
             None, {"current": r.choice([0, 3600.0, NAN, None])}]),
         "vm": {"used": r.choice([0, 1, 8 * 2 ** 30, NAN]),
                "percent": r.choice([0, 42.0, None]),
                "total": 32 * 2 ** 30, "available": 20 * 2 ** 30}},
    ])
    nv = r.choice([
        None, NV_OK,
        {"temp": r.choice([0, 55.0, NAN, None]),
         "load": r.choice([0, 30.0, NAN, None]),
         "power": r.choice([0, -1000, 120000, NAN]),
         "clock": r.choice([0, 2100.0, INF, None]),
         "vram_used": r.choice([0, 4 * 2 ** 30, NAN])},
    ])
    hw = r.choice([
        None, b"", _shared_full(), _shared_dead(), _shared_two_tsensor(),
        _shared_dup(), _shared_bad_sig(), _shared_empty_records(),
        _shared_nan_zero(), _shared_no_sensor(),
    ])
    lhm = r.choice([
        None, {}, LHM_FULL, LHM_TCTL, LHM_TDIE, LHM_NAN, LHM_NONE,
        LHM_ODD1, LHM_COMMA,
        {"T_Sensor": r.choice([33.5, [33.5, "°C"], ["33,5", "°C"],
                               [None, "°C"]])},
    ])
    leak = r.choice([
        None, {}, LEAK_OK, LEAK_MIX,
        {"pressure_mbar": r.choice([1013.0, "1013,5", NAN, None]),
         "temp1": r.choice([0, 31.5, INF, True]),
         "pump_rpm": r.choice([1800, "1800", None, ""])},
    ])
    d5 = r.choice([
        None, {}, D5_OK, D5_MIX,
        {"coolant": r.choice([0, 34.5, NAN, "34,5"]),
         "pump": {"rpm": r.choice([0, 2400, -1, "x"]), "pct": 50},
         "fan": {"rpm": r.choice([0, 800, -5])}},
    ])
    return _mk(
        source=r.choice(["auto", "lhm", "basic", "hwinfo", "", None, 5]),
        water_source=r.choice([
            "auto", None, "", "  auto  ", 5,
            "[HWiNFO-REG] Nuvoton / T_Sensor",
            "[HWiNFO-REG] IT87 / T_Sensor",
            "[HWiNFO-REG] Không tồn tại / T_Sensor",
            "[HWiNFO] Nuvoton / T_Sensor", "[HWiNFO] IT87 / T_Sensor",
            "[Tự đọc] Nhiệt độ nước", "[Tự đọc] T_Sensor",
            "[Tự đọc] CPU / Core (Tctl/Tdie)",
            "  [HWiNFO] Nuvoton / T_Sensor  ",
        ]),
        ps=ps, nv=nv, hw=hw,
        reg=r.choice([None, [], REG_FULL, REG_TWO_TSENSOR, REG_VIET,
                      REG_WATER_EN, REG_MIX]),
        lhm=lhm, leak=leak, d5=d5,
        fps=r.choice([None, 0, 59.94, NAN, INF, 144.0]),
    )


def build_cases(seed, total=80):
    rng = random.Random(seed)
    cases = _base_cases()
    while len(cases) < total:
        cases.append(_random_case(rng))
    return cases


# ============================================================ MAIN ==========


def main(argv=None):
    ap = argparse.ArgumentParser(description="Ghi mau parity SensorHub.read (gop cam bien)")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args(argv)
    cases = build_cases(args.seed)
    rec = record_hub.Rec()
    for i in range(len(cases)):
        raw = cases[i]
        cases[i] = None
        run_case(rec, raw)
    lines = [json.dumps(o, ensure_ascii=False, separators=(",", ":"))
             for o in rec.lines]
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        for ln in lines:
            f.write(ln + "\n")
    n_err = sum(1 for o in rec.lines if "err" in o)
    print(f"{len(rec.lines)} dong, {n_err} loi, fn={FN}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
