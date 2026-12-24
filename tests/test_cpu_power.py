"""Test cong suat CPU trong telemetry (cpu_power)."""

from __future__ import annotations

import os
import sys
import threading
import time
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import astryx_api

REAL_KEY = ("[HWiNFO-REG] CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced / "
            "Mức tiêu thụ toàn bộ nguồn của CPU")


def _bare_ctrl():
    ctrl = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
    ctrl._cpu_power = None
    ctrl._cpu_power_ts = 0.0
    return ctrl


class _Runner:
    running = False


class _Turzx:
    def info(self):
        return {"connected": False}


class _Updater:
    def telemetry(self):
        return {}


def _telemetry_ctrl(power=None, ts=0.0):
    ctrl = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
    ctrl._lock = threading.RLock()
    ctrl._gpu_sample = {}
    ctrl._cpu_temp = None
    ctrl._ram_temp = None
    ctrl._cpu_clock = None
    ctrl._cpu_clock_ts = 0.0
    ctrl._cpu_power = power
    ctrl._cpu_power_ts = ts
    ctrl._mb_rows = []
    ctrl._fan_snap = []
    ctrl._fan_temps = {}
    ctrl._fan_targets = {}
    ctrl.live_runner = _Runner()
    ctrl.gpu_feed = _Runner()
    ctrl._vga_lcd_on = True
    ctrl.mb_temp = _Runner()
    ctrl.gpu_temp_led = _Runner()
    ctrl._mb_temp_sample = None
    ctrl._vga_temp_sample = None
    ctrl._upload_progress = {"target": "", "pct": 0.0, "active": False, "msg": ""}
    ctrl._connection_status = lambda: {}
    ctrl._ssd_tel = lambda: {}
    ctrl._ram_tel = lambda: {}
    ctrl.turzx_runner = _Turzx()
    ctrl._water_tel = lambda: {}
    ctrl._aqua_tel = lambda: {}
    ctrl.updater = _Updater()
    return ctrl


class TestCpuPower(unittest.TestCase):
    def test_real_hwinfo_key_and_confusers(self):
        ctrl = _bare_ctrl()
        ctrl._absorb_power({
            "[HWiNFO-REG] GPU [#0]: NVIDIA GeForce RTX 5080 / GPU Package Power": (312.5, "W"),
            "[HWiNFO-REG] CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced / Core 0 Package Power": (12.3, "W"),
            "[HWiNFO-REG] CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced / CPU SoC Power": (22.0, "W"),
            "[HWiNFO-REG] CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced / CPU PPT Limit": (100.0, "%"),
            "[HWiNFO-REG] CPU [#0]: AMD Ryzen 9 9950X3D: Enhanced / Accumulated CPU Power": (299343671.0, "W"),
            "[D5 NEXT] Công suất bơm": (5.2, "W"),
            REAL_KEY: (58.587, "W"),
        })
        self.assertAlmostEqual(ctrl._cpu_power, 58.587)
        tel = _telemetry_ctrl(ctrl._cpu_power, ctrl._cpu_power_ts).get_telemetry()
        self.assertEqual(tel["cpu_power"], 59)

    def test_self_read_package_power(self):
        ctrl = _bare_ctrl()
        ctrl._absorb_power({"[Tự đọc] CPU / Package Power": (75.25, "W")})
        self.assertAlmostEqual(ctrl._cpu_power, 75.25)
        tel = _telemetry_ctrl(ctrl._cpu_power, ctrl._cpu_power_ts).get_telemetry()
        self.assertEqual(tel["cpu_power"], 75)

    def test_invalid_values_ignored(self):
        for bad in (float("nan"), float("inf"), -float("inf"), 0, -1.0, 1000.1, 1001, "abc", None):
            ctrl = _bare_ctrl()
            ctrl._absorb_power({REAL_KEY: (bad, "W")})
            self.assertIsNone(ctrl._cpu_power, bad)
            tel = _telemetry_ctrl(ctrl._cpu_power, ctrl._cpu_power_ts).get_telemetry()
            self.assertIsNone(tel["cpu_power"], bad)

    def test_invalid_value_keeps_previous(self):
        ctrl = _bare_ctrl()
        ctrl._absorb_power({REAL_KEY: (58.587, "W")})
        old_ts = ctrl._cpu_power_ts
        ctrl._absorb_power({REAL_KEY: (0, "W")})
        self.assertAlmostEqual(ctrl._cpu_power, 58.587)
        self.assertEqual(ctrl._cpu_power_ts, old_ts)

    def test_stale_values_return_none(self):
        fresh = _telemetry_ctrl(60.0, time.monotonic()).get_telemetry()
        self.assertEqual(fresh["cpu_power"], 60)
        stale = _telemetry_ctrl(60.0, time.monotonic() - astryx_api.TEMP_CACHE_TTL - 1.0).get_telemetry()
        self.assertIsNone(stale["cpu_power"])

    def test_missing_attributes_no_error(self):
        ctrl = _telemetry_ctrl()
        del ctrl._cpu_power
        del ctrl._cpu_power_ts
        tel = ctrl.get_telemetry()
        self.assertIsNone(tel["cpu_power"])

    def test_clock_and_power_errors_isolated(self):
        class Hub:
            def read(self):
                return {REAL_KEY: (58.587, "W"), "CPU / Clock": (4200.0, "MHz")}

        def _hub_ctrl():
            ctrl = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
            ctrl._sensor_hub_lock = threading.Lock()
            ctrl._sensor_hub = None
            ctrl.cfg = {"live": {}}
            ctrl.applied = {}
            ctrl._log = lambda _m: None
            return ctrl

        ctrl = _hub_ctrl()
        ctrl._absorb_clock = mock.Mock(side_effect=RuntimeError("clock hong"))
        with mock.patch.object(astryx_api.RL, "SensorHub", return_value=Hub()):
            ctrl._get_hub().read()
        self.assertAlmostEqual(ctrl._cpu_power, 58.587)

        ctrl = _hub_ctrl()
        ctrl._absorb_power = mock.Mock(side_effect=RuntimeError("power hong"))
        with mock.patch.object(astryx_api.RL, "SensorHub", return_value=Hub()):
            ctrl._get_hub().read()
        self.assertAlmostEqual(ctrl._cpu_clock, 4200.0)


if __name__ == "__main__":
    unittest.main()
