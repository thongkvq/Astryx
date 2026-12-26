#!/usr/bin/env python3
"""Ghi snapshot du lieu giao dien (gia, tat ca tab deu co noi dung) ra rust/app/fixtures/ui.json.

Chay duoc tren Linux khong can phan cung/Windows; khong ghi dia (tru file --out),
khong co ten nguoi dung, duong dan that hay so se-ri. Cung --seed cho ra cung file tung byte.
"""

from __future__ import annotations

import argparse
import copy
import datetime as _dt
import json
import os
import random
import struct
import sys
import tempfile
import time
from unittest import mock

# Dong bang mui gio truoc khi import module nao dung localtime/fromtimestamp
os.environ["TZ"] = "UTC"
if hasattr(time, "tzset"):
    time.tzset()

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

# Moc thoi gian co dinh: 2026-12-24 12:00:00 UTC
FIXED_EPOCH = 1798113600.0
FIXED_MONO = 1000.0
FIXED_DT_UTC = _dt.datetime(2026, 12, 24, 12, 0, 0, tzinfo=_dt.timezone.utc)
FIXED_DT_NAIVE = _dt.datetime(2026, 12, 24, 12, 0, 0)
_ORIG_STRFTIME = time.strftime
_FIXED_GM = time.gmtime(FIXED_EPOCH)


class _FrozenDatetime(_dt.datetime):
    @classmethod
    def now(cls, tz=None):
        if tz is None:
            return FIXED_DT_NAIVE
        return FIXED_DT_UTC.astimezone(tz)

    @classmethod
    def utcnow(cls):
        return FIXED_DT_NAIVE

    @classmethod
    def fromtimestamp(cls, t, tz=None):
        if tz is None:
            return _dt.datetime.fromtimestamp(float(t), tz=_dt.timezone.utc).replace(tzinfo=None)
        return _dt.datetime.fromtimestamp(float(t), tz=tz)


# ---------------------------------------------------------------- HID gia cho Aqua --
def _put_u16(buf: bytearray, off: int, val: int) -> None:
    struct.pack_into(">H", buf, off, int(val))


def _make_aqua_reports(aqua_ctl):
    def _rgb(effect, colors=None):
        spec = aqua_ctl._EFFECTS[effect]
        return {
            "effect": effect,
            "colors": list(colors) if colors is not None else list(spec["defaults"]),
            "params": {},
            "flags": {},
        }

    # D5 NEXT config report (809 bytes)
    d5 = bytearray(809)
    d5[0] = aqua_ctl.CFG_REPORT_ID
    base = aqua_ctl.CH_BASE["pump"]
    d5[base] = 0
    _put_u16(d5, base + 1, 7000)
    _put_u16(d5, base + 3, 0)
    for i in range(16):
        _put_u16(d5, base + 0x15 + 2 * i, (24 + i) * 100)
        _put_u16(d5, base + 0x35 + 2 * i, min(100, 40 + i * 4) * 100)
    _put_u16(d5, 0x39, 2000)
    _put_u16(d5, 0x3B, 9000)
    _put_u16(d5, 0x3D, 10000)

    base = aqua_ctl.CH_BASE["fan"]
    d5[base] = 2
    _put_u16(d5, base + 1, 5500)
    _put_u16(d5, base + 3, 0)
    for i in range(16):
        _put_u16(d5, base + 0x15 + 2 * i, (24 + i) * 100)
        _put_u16(d5, base + 0x35 + 2 * i, min(100, 30 + i * 5) * 100)
    _put_u16(d5, 0x30, 0)
    _put_u16(d5, 0x32, 10000)
    _put_u16(d5, 0x34, 10000)

    d5[237] = 204  # ~80%
    d5[239] = 0x00
    ring = aqua_ctl.encode_rgb_block(bytearray(67), "d5", _rgb("breathing", ["#ff0a2b"]))
    header = aqua_ctl.encode_rgb_block(bytearray(67), "d5", _rgb("single", ["#3fb6e8"]))
    d5[aqua_ctl.RGB_OFF[("d5", "ring")]:aqua_ctl.RGB_OFF[("d5", "ring")] + 67] = ring
    d5[aqua_ctl.RGB_OFF[("d5", "header")]:aqua_ctl.RGB_OFF[("d5", "header")] + 67] = header
    aqua_ctl.set_report_crc(d5)

    # LEAKSHIELD config report (750 bytes)
    leak = bytearray(750)
    leak[0] = aqua_ctl.CFG_REPORT_ID
    leak[571] = 179  # ~70%
    leak[573] = 0x01
    lring = aqua_ctl.encode_rgb_block(bytearray(67), "leak", _rgb("rainbow"))
    leak[aqua_ctl.RGB_OFF[("leak", "ring")]:aqua_ctl.RGB_OFF[("leak", "ring")] + 67] = lring
    aqua_ctl.set_report_crc(leak)
    return bytes(d5), bytes(leak)


def _make_d5_live():
    return {
        "connected": True,
        "coolant": 31.2,
        "flow_lh": 128.4,
        "v12": 11.98,
        "v5": 4.96,
        "firmware": 1027,
        "power_cycles": 312,
        "pump": {"pct": 70.0, "rpm": 3980, "watt": 13.85, "ma": 1156, "volt": 11.98},
        "fan": {"pct": 55.0, "rpm": 1180, "watt": 2.42, "ma": 202, "volt": 11.98},
        "ts": FIXED_EPOCH,
    }


def _make_leak_live():
    return {
        "connected": True,
        "pressure_mbar": -162.5,
        "pressure_min": -180.0,
        "pressure_target": -160.0,
        "pressure_max": -120.0,
        "temp1": 29.4,
        "temp2": None,
        "pump_rpm": 3980.0,
        "flow_lh": 128.4,
        "reservoir_ml": 1000.0,
        "filled_ml": 820.0,
        "ts": FIXED_EPOCH,
    }


class _FakeHidDev:
    def __init__(self, path: str, report: bytes):
        self.path = path
        self.report = bytes(report)


class _FakeHidHandle:
    def __init__(self, devs):
        self._devs = devs
        self._dev = None

    def open_path(self, path):
        for d in self._devs.values():
            if d.path == path:
                self._dev = d
                return
        raise OSError("khong co path")

    def close(self):
        self._dev = None

    def get_feature_report(self, _rid, _length):
        return list(self._dev.report)


class _FakeHid:
    def __init__(self, aqua_ctl, d5_rep: bytes, leak_rep: bytes):
        self._vid = aqua_ctl.VID
        self._iface = aqua_ctl.INTERFACE
        self._up = aqua_ctl.USAGE_PAGE
        self._devs = {
            aqua_ctl.D5_PID: _FakeHidDev("fake-d5", d5_rep),
            aqua_ctl.LEAK_PID: _FakeHidDev("fake-leak", leak_rep),
        }

    def enumerate(self, vid, pid):
        if vid != self._vid or pid not in self._devs:
            return []
        return [{
            "path": self._devs[pid].path,
            "interface_number": self._iface,
            "usage_page": self._up,
            "vendor_id": vid,
            "product_id": pid,
        }]

    def device(self):
        return _FakeHidHandle(self._devs)


# ---------------------------------------------------------------- Cam bien gia --
class _FakeHub:
    def __init__(self):
        self.source = "lhm"
        self.lhm = None
        self._data = {
            "[Tổng hợp] CPU Package (Tctl/Tdie)": (54.5, "°C"),
            "[Tổng hợp] RAM nóng nhất (SPD Hub)": (41.2, "°C"),
            "[Tổng hợp] Nước làm mát": (31.2, "°C"),
            "[Tổng hợp] FPS (game đang chạy)": (144.0, "FPS"),
            "[Tự đọc] CPU / Core (Tctl/Tdie)": (54.5, "°C"),
            "[Tự đọc] CPU / CCD1 (Tdie)": (52.1, "°C"),
            "[Tự đọc] CPU / Package Power": (78.4, "W"),
            "[Tự đọc] CPU / Clock": (5450.0, "MHz"),
            "[Tự đọc] CPU / Load": (22.5, "%"),
            "[Tự đọc] RAM / DIMM A2": (40.8, "°C"),
            "[Tự đọc] RAM / DIMM B2": (41.2, "°C"),
            "[Tự đọc] RAM / Load": (45.2, "%"),
            "[Tự đọc] SSD / NVMe Drive 1 (2 TB)": (42.0, "°C"),
            "[Tự đọc] SSD / NVMe Drive 2 (4 TB)": (38.0, "°C"),
            "[HWiNFO] ASUS ROG CROSSHAIR X870E GLACIAL (Nuvoton NCT6701D) / T_Sensor": (31.2, "°C"),
            "[HWiNFO] ASUS ROG LEAKSHIELD / Lưu lượng": (128.4, "l/h"),
            "[HWiNFO] ASUS ROG LEAKSHIELD / Áp suất": (-162.5, "mbar"),
            "[HWiNFO] Aqua Computer D5 NEXT / Nhiệt nước": (31.2, "°C"),
        }

    def read(self):
        return dict(self._data)


class _FakeLhmReader:
    def __init__(self):
        self.ok = True
        self.error = None
        self.storage_ts = FIXED_MONO - 2.0
        self.storage_interval = 4.0
        self.ram_active = True
        self.storage = [
            {
                "id": "/nvme/0",
                "name": "NVMe Drive 1 (2 TB)",
                "idx": 0,
                "kind": "NVMe",
                "temp": 42.0,
                "health": 99.0,
                "spare": 100.0,
                "used_pct": 54.3,
                "written_gb": 18420.5,
                "read_gb": 24110.2,
                "r_bps": 12450000.0,
                "w_bps": 4820000.0,
                "activity": 4.2,
            },
            {
                "id": "/nvme/1",
                "name": "NVMe Drive 2 (4 TB)",
                "idx": 1,
                "kind": "NVMe",
                "temp": 38.0,
                "health": 100.0,
                "spare": 100.0,
                "used_pct": 31.8,
                "written_gb": 5120.0,
                "read_gb": 9840.4,
                "r_bps": 1050000.0,
                "w_bps": 640000.0,
                "activity": 1.1,
            },
        ]

    def set_storage(self, _iv):
        pass

    def set_ram_active(self, _on):
        pass

    def read_storage_once(self, timeout=3.0):
        return True

    def storage_snapshot(self, with_hist=True):
        h0 = [40.0, 40.5, 41.0, 41.2, 41.5, 41.8, 42.0, 42.0, 41.9, 42.0]
        h1 = [37.0, 37.2, 37.5, 37.5, 37.8, 38.0, 38.0, 37.9, 38.0, 38.0]
        hists = {"/nvme/0": h0, "/nvme/1": h1}
        maxs = {"/nvme/0": 45.0, "/nvme/1": 40.0}
        out = []
        for d in self.storage:
            x = dict(d)
            x["max"] = maxs[d["id"]]
            if with_hist:
                x["hist"] = list(hists[d["id"]])
            out.append(x)
        return {"drives": out, "age": 1.5, "read_ms": 6.4, "on": True}

    def ram_snapshot(self):
        return {
            "sticks": [
                {
                    "name": "DIMM A2",
                    "temp": 40.8,
                    "max": 43.2,
                    "hist": [39.5, 39.8, 40.0, 40.2, 40.4, 40.5, 40.7, 40.8],
                },
                {
                    "name": "DIMM B2",
                    "temp": 41.2,
                    "max": 43.8,
                    "hist": [39.9, 40.1, 40.4, 40.6, 40.8, 41.0, 41.1, 41.2],
                },
            ],
            "ago": 2.4,
            "ms": 11.2,
            "interval": 10,
            "active": True,
        }


class _FakeTurzxRunner:
    def __init__(self, history):
        self.running = True
        self.history = history

    def start(self):
        self.running = True

    def restart(self):
        self.running = True

    def stop(self):
        self.running = False

    def info(self):
        return {
            "connected": True,
            "error": "",
            "firmware": "1.0.0",
            "mode": "frames",
            "active": "goc",
            "state": "running",
        }


def _fake_quota_block():
    return {
        "stale": False,
        "pools": [
            {
                "id": "claude",
                "name": "Claude",
                "buckets": [
                    {"label": "5h", "left": 68.0, "reset": "2026-12-24T15:00:00+00:00", "verdict": None},
                    {"label": "tuần", "left": 74.0, "reset": "2026-12-29T00:00:00+00:00", "verdict": None},
                ],
            },
            {
                "id": "chatgpt",
                "name": "GPT Plus",
                "buckets": [
                    {"label": "5h", "left": 84.0, "reset": "2026-12-24T15:30:00+00:00", "verdict": "ổn"},
                    {"label": "tuần", "left": 46.0, "reset": "2026-12-29T12:00:00+00:00", "verdict": "ổn"},
                ],
            },
            {
                "id": "chatgptbiz",
                "name": "GPT Biz",
                "buckets": [
                    {"label": "5h", "left": 16.0, "reset": "2026-12-24T16:00:00+00:00", "verdict": "gấp"},
                    {"label": "tuần", "left": 76.0, "reset": "2026-12-30T00:00:00+00:00", "verdict": "ổn"},
                ],
            },
            {
                "id": "gemini",
                "name": "Gemini",
                "buckets": [
                    {"label": "5h", "left": 92.5, "reset": "2026-12-24T16:30:00+00:00", "verdict": "ổn"},
                    {"label": "tuần", "left": 96.0, "reset": "2026-12-30T00:00:00+00:00", "verdict": "ổn"},
                ],
            },
            {
                "id": "opencode",
                "name": "DeepSeek",
                "buckets": [
                    {"label": "5h", "left": 98.0, "reset": "2026-12-24T17:00:00+00:00", "verdict": "DƯ"},
                    {"label": "tuần", "left": 95.0, "reset": "2026-12-31T00:00:00+00:00", "verdict": "DƯ"},
                    {"label": "tháng", "left": 99.0, "reset": "2027-01-01T00:00:00+00:00", "verdict": "DƯ"},
                ],
            },
        ],
    }


def _fake_fan_snap():
    rows = [
        (0, "Fan #1", 1280.0, 48.0, "Software", True),
        (1, "Fan #2", 1150.0, 42.0, "Software", True),
        (2, "Fan #3", 1140.0, 42.0, "Software", True),
        (3, "Fan #4", 0.0, 30.0, "Default", True),
        (4, "Fan #5", 1320.0, 52.0, "Software", True),
        (5, "Fan #6", 2850.0, 75.0, "Software", True),
        (6, "Fan #7", 1180.0, 45.0, "Default", True),
    ]
    return [
        {
            "id": str(idx),
            "idx": idx,
            "hw_name": name,
            "rpm": rpm,
            "pwm": pwm,
            "ctrl_mode": cmode,
            "has_ctrl": has_ctrl,
        }
        for idx, name, rpm, pwm, cmode, has_ctrl in rows
    ]


def _import_astryx_api_safely():
    """Import astryx_api ma khong tao thu muc logs/ hay file astryx.log trong repo."""
    orig_makedirs = os.makedirs
    logs_dir = os.path.abspath(os.path.join(ROOT, "logs"))

    def guarded_makedirs(name, mode=0o777, exist_ok=False):
        if os.path.abspath(str(name)) == logs_dir:
            raise OSError("chan tao logs/ khi record_ui")
        return orig_makedirs(name, mode=mode, exist_ok=exist_ok)

    with tempfile.TemporaryDirectory() as tmp_local:
        with mock.patch.dict(os.environ, {"LOCALAPPDATA": tmp_local}), \
             mock.patch("os.makedirs", side_effect=guarded_makedirs):
            import astryx_api as API
            API.LOG_FILE = None
            return API


def build_ui_fixture(seed: int = 1) -> dict:
    random.seed(seed)
    API = _import_astryx_api_safely()

    import aqua_ctl
    import aqua_d5next
    import aqua_leakshield
    import rog_lcd as RL
    import tray as TRAY
    import turzx.quota as TQUOTA
    import turzx_screen as TS
    import ui_extras as UX

    fake_d5_live = _make_d5_live()
    fake_leak_live = _make_leak_live()
    d5_rep, leak_rep = _make_aqua_reports(aqua_ctl)
    fake_hid = _FakeHid(aqua_ctl, d5_rep, leak_rep)

    class _FakeD5Reader:
        def start(self):
            return self

        def snapshot(self):
            return copy.deepcopy(fake_d5_live)

    class _FakeLeakReader:
        def start(self):
            return self

        def snapshot(self):
            return copy.deepcopy(fake_leak_live)

    class _FakePsutilVm:
        total = 32 * 1024 * 1024 * 1024
        available = 17_500_000_000

    class _FakePsutil:
        @staticmethod
        def virtual_memory():
            return _FakePsutilVm()

        @staticmethod
        def process_iter(_attrs=None):
            return []

    cfg_default = copy.deepcopy(RL.DEFAULT_CONFIG)
    cfg_default["ui_theme"] = "dark"
    cfg_default["ui_skin"] = "rog"
    cfg_default["ui_scale"] = 100
    cfg_default["brightness"] = 85
    cfg_default["mode"] = RL.MODE_HWMON

    # Nhap san cau hinh quat co duong cong nuoc + bom cho sinh dong
    cfg_default["mb_fan"] = {
        "sel": "0",
        "hide_zero": False,
        "restore_on_exit": True,
        "preset": "balanced",
        "channels": {
            "0": {"label": "Quạt két trên", "spot": "cpu_fan", "mode": "curve", "fixed": 50,
                  "pump": False, "min_pct": 30, "source": "water",
                  "points": [[28, 30], [31, 45], [35, 70], [40, 100]], "hyst": 2.0},
            "1": {"label": "Quạt thùng trước", "spot": "cha_fan1", "mode": "curve", "fixed": 45,
                  "pump": False, "min_pct": 30, "source": "cpu",
                  "points": [[35, 30], [50, 45], [70, 72], [85, 100]], "hyst": 3.0},
            "2": {"label": "Quạt thùng dưới", "spot": "cha_fan2", "mode": "curve", "fixed": 45,
                  "pump": False, "min_pct": 30, "source": "gpu",
                  "points": [[35, 30], [50, 45], [70, 72], [85, 100]], "hyst": 3.0},
            "3": {"label": "Quạt dự phòng", "spot": "rad_fan1", "mode": "bios", "fixed": 50,
                  "pump": False, "min_pct": 30, "source": "cpu",
                  "points": [[35, 30], [50, 45], [70, 72], [85, 100]], "hyst": 3.0},
            "4": {"label": "Quạt két sau", "spot": "rad_fan2", "mode": "curve", "fixed": 50,
                  "pump": False, "min_pct": 30, "source": "water",
                  "points": [[28, 32], [32, 50], [36, 75], [40, 100]], "hyst": 2.0},
            "5": {"label": "Bơm phụ", "spot": "w_pump1", "mode": "fixed", "fixed": 75,
                  "pump": True, "min_pct": 35, "source": "water",
                  "points": [[28, 40], [32, 60], [36, 80], [40, 100]], "hyst": 2.0},
            "6": {"label": "Quạt VRM", "spot": "w_pump2", "mode": "bios", "fixed": 50,
                  "pump": False, "min_pct": 30, "source": "cpu",
                  "points": [[35, 30], [50, 45], [70, 72], [85, 100]], "hyst": 3.0},
        },
    }
    cfg_default["mb_led"] = {
        "sync": True,
        "all": {"mode": "Breathing", "color": "#ff0a2b"},
        "temp": {
            "source": "water",
            "t_low": 28.0,
            "t_high": 40.0,
            "colors": ["#3fb6e8", "#1fd18b", "#ff9500", "#ff0a2b"],
            "alarm_flash": True,
        },
    }
    cfg_default["ram_led"] = {
        "enabled": True,
        "sync_mb": True,
        "effect": "static",
        "color": "#ff0a2b",
        "speed": 2,
        "brightness": 85,
    }
    cfg_default["water"] = {
        "source": "auto",
        "alarm_temp": 42.0,
        "alarm_pressure_mbar": -50.0,
    }
    cfg_default["ssd"] = {
        "alert_on": True,
        "alert_c": 68,
        "sel": "/nvme/0",
    }

    fake_hub = _FakeHub()
    fake_lhm = _FakeLhmReader()

    with tempfile.TemporaryDirectory() as tmp_cfg:
        fake_aqua_mgr = aqua_ctl.AquaManager(
            log=lambda _m: None,
            hid=fake_hid,
            sleep=lambda _s: None,
            clock=lambda: FIXED_MONO,
            config_dir=tmp_cfg,
        )

        # Dong bang thoi gian + mock toan bo phan cung / mang / dia
        with mock.patch("time.time", return_value=FIXED_EPOCH), \
             mock.patch("time.monotonic", return_value=FIXED_MONO), \
             mock.patch("time.strftime", side_effect=lambda fmt, *a: _ORIG_STRFTIME(fmt, a[0] if a else _FIXED_GM)), \
             mock.patch.object(TS, "datetime", _FrozenDatetime), \
             mock.patch.object(TQUOTA, "datetime", _FrozenDatetime), \
             mock.patch.object(TQUOTA, "load", return_value=_fake_quota_block()), \
             mock.patch.object(RL, "load_config", return_value=copy.deepcopy(cfg_default)), \
             mock.patch.object(RL, "save_config", return_value=None), \
             mock.patch.object(UX, "used_slots", return_value=[0, 1]), \
             mock.patch.object(TRAY, "autostart_enabled", return_value=False), \
             mock.patch.object(API, "_load_sysinfo_cache", return_value=None), \
             mock.patch.object(API, "_save_sysinfo_cache", return_value=False), \
             mock.patch.object(API, "get_system_theme", return_value="dark"), \
             mock.patch.object(API.AstryxController, "_start_rig_detect", return_value=None), \
             mock.patch.object(aqua_d5next, "shared", return_value=_FakeD5Reader()), \
             mock.patch.object(aqua_leakshield, "shared", return_value=_FakeLeakReader()), \
             mock.patch.object(TS, "video_convert_available", return_value=False), \
             mock.patch.dict(sys.modules, {"psutil": _FakePsutil}):

            ctrl = API.AstryxController()
            ctrl.LOG_FILE = None
            ctrl._aqua_mgr_inst = fake_aqua_mgr
            ctrl._get_hub = lambda: fake_hub
            ctrl._ssd_reader = lambda: fake_lhm
            hist = TS.History()
            for i in range(12):
                hist.extend(
                    {
                        "cpu_temp": 52.0 + (i % 4) * 0.8,
                        "gpu_temp": 42.5 + (i % 3) * 0.7,
                        "water_temp": 30.8 + (i % 4) * 0.15,
                        "cpu_load": 18.0 + (i % 5) * 2.5,
                        "gpu_load": 24.0 + (i % 4) * 3.0,
                    }
                )
            ctrl.turzx_runner = _FakeTurzxRunner(hist)
            ctrl._aqua_proc_refresh = lambda: None
            ctrl._aqua_proc_val = False

            # Gia lap trang thai ket noi va cam bien song
            ctrl.lcd_dev.hid = object()   # is_open -> True
            ctrl.live_runner = type("_FakeLiveRunner", (), {"running": True})()
            ctrl.aura.h = object()        # is_open -> True
            ctrl.fan_ctrl._sio = object() # is_open -> True
            ctrl.ram_led.detect = lambda: [
                {"addr": 0x71, "name": "AUDA0-E6K5-0101", "leds": 8},
                {"addr": 0x73, "name": "AUDA0-E6K5-0101", "leds": 8},
            ]

            ctrl._cpu_temp = 54.5
            ctrl._ram_temp = 41.2
            ctrl._temp_ts = FIXED_MONO
            ctrl._cpu_clock = 5450.0
            ctrl._cpu_clock_ts = FIXED_MONO
            ctrl._cpu_power = 78.4
            ctrl._cpu_power_ts = FIXED_MONO
            ctrl._gpu_sample = {
                "temp": 44.0,
                "pw": 115.0,
                "clk": 2760.0,
                "use": 28.0,
                "mu": 42.0,
                "fan": 0.0,
                "mclk": 15001.0,
            }
            ctrl._mb_rows = [
                ["CPU", "55°C"],
                ["GPU", "44°C"],
                ["WATER", "31.2°C"],
                ["RAM", "41.2°C"],
            ]
            ctrl._fan_snap = _fake_fan_snap()
            ctrl._fan_temps = {
                "cpu": 54.5,
                "gpu": 44.0,
                "ram": 41.2,
                "water": 31.2,
                "ssd": 42.0,
            }
            ctrl._fan_targets = {
                "0": [48, 31.2],
                "1": [42, 54.5],
                "2": [42, 44.0],
                "4": [52, 31.2],
                "5": [75, 31.2],
            }
            ctrl._mb_temp_sample = {
                "temp": 54.5,
                "ema": 54.2,
                "color": "#ff3b2f",
                "source": "cpu",
                "alarm": False,
            }
            ctrl._ram_procs = [
                {"name": "astryx.exe", "bytes": 148 * 1024 * 1024},
                {"name": "browser.exe", "bytes": 1240 * 1024 * 1024},
                {"name": "editor.exe", "bytes": 820 * 1024 * 1024},
                {"name": "game_client.exe", "bytes": 510 * 1024 * 1024},
                {"name": "system_shell.exe", "bytes": 215 * 1024 * 1024},
            ]
            # Lich su nhiet nuoc 15 diem
            for i in range(15):
                t_val = round(30.6 + (i % 5) * 0.15, 2)
                ctrl._water_hist.append([round(FIXED_EPOCH - (14 - i) * 5.0, 3), t_val])
            ctrl._water_alarm = None

            # Dam bao log sach, khong chua duong dan/ten may
            ctrl._logs.clear()
            ctrl._logs.extend([
                "[12:00:00] Khởi động Astryx (dữ liệu mẫu).",
                "[12:00:00] Màn hình 5\" ROG Glacial: đã kết nối.",
                "[12:00:00] Đèn ARGB main & RAM ENE: đã sẵn sàng (2 thanh RAM).",
                "[12:00:00] Quạt & bơm mainboard: đã nhận 7 kênh (NCT6701D).",
                "[12:00:00] Aqua Computer: đã nhận D5 NEXT và LEAKSHIELD.",
                "[12:00:00] Màn TURZX 5.2\": đã kết nối (chế độ frames).",
            ])

            js = API.AstryxJsApi(ctrl)

            # Lay snapshot SSD va RAM rieng (de MockBackend bat/tat theo ssd_watch va ui_state)
            ctrl._ssd_watch = True
            poll_ssd = ctrl._ssd_tel()
            ctrl._ssd_watch = False

            ctrl._ui_view = ("mb", "ram")
            poll_ram = ctrl._ram_tel()
            ctrl._ui_view = ("home", "")

            # Ghi bootstrap, poll va tat ca ham doc
            bootstrap = js.bootstrap()
            # Giu log sach sau khi bootstrap ghi them dong "Giao dien: da nap xong..."
            logs = js.get_logs()
            poll = js.poll()
            rig_info = js.rig_info()
            update_info = js.update_info()
            mb_lcd_scan_sensors = js.mb_lcd_scan_sensors()
            led_presets = js.led_presets()
            led_temp_defaults = {
                src: js.led_temp_defaults(src)
                for src in ("cpu", "gpu", "water", "max")
            }
            ram_led_info = js.ram_led_info()
            water_info = js.water_info()
            water_default_curve = js.water_default_curve()
            aqua_info = js.aqua_info(True)
            turzx_info = js.turzx_info()
            turzx_sources = js.turzx_sources()
            turzx_widget_types = js.turzx_widget_types()
            turzx_templates = js.turzx_templates()
            turzx_preview = {
                "_default": js.turzx_preview(None),
                "goc": js.turzx_preview("goc"),
                "doc": js.turzx_preview("doc"),
            }

            return {
                "meta": {
                    "seed": int(seed),
                    "fixed_epoch": FIXED_EPOCH,
                    "app_version": API.VERSION,
                },
                "bootstrap": bootstrap,
                "rig_info": rig_info,
                "poll": poll,
                "poll_ssd": poll_ssd,
                "poll_ram": poll_ram,
                "get_logs": logs,
                "update_info": update_info,
                "mb_lcd_scan_sensors": mb_lcd_scan_sensors,
                "led_presets": led_presets,
                "led_temp_defaults": led_temp_defaults,
                "ram_led_info": ram_led_info,
                "water_info": water_info,
                "water_default_curve": water_default_curve,
                "aqua_info": aqua_info,
                "turzx_info": turzx_info,
                "turzx_sources": turzx_sources,
                "turzx_widget_types": turzx_widget_types,
                "turzx_templates": turzx_templates,
                "turzx_preview": turzx_preview,
            }


def main():
    ap = argparse.ArgumentParser(description="Ghi du lieu UI gia cho ban Rust")
    ap.add_argument("--seed", type=int, default=1, help="Seed co dinh (mac dinh 1)")
    ap.add_argument(
        "--out",
        default=os.path.join(ROOT, "rust", "app", "fixtures", "ui.json"),
        help="Duong dan file JSON dau ra",
    )
    args = ap.parse_args()

    doc = build_ui_fixture(seed=args.seed)
    out_path = os.path.abspath(args.out)
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    text = json.dumps(doc, ensure_ascii=False, indent=2) + "\n"
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


if __name__ == "__main__":
    main()
