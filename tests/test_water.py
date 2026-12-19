"""Test backend nuoc lam mat: VSB HWiNFO, LEAKSHIELD, quat theo nhiet nuoc, canh bao."""

from __future__ import annotations

import os
import struct
import sys
import threading
import time
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import aqua_leakshield
import fan_mb
import hwinfo_vsb
import rog_lcd as RL
import turzx_screen as TS
import water_cfg

FIXTURE = os.path.join(ROOT, "tests", "fixtures", "hwinfo_vsb.json")
FULL_FIXTURE = os.path.join(ROOT, "tests", "fixtures", "hwinfo_vsb_full.json")
TS_KEY = "ASUS ROG CROSSHAIR X870E GLACIAL (Nuvoton NCT6701D) / T_Sensor"
WATER_POINTS = [[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]]


class TestVsb(unittest.TestCase):
    def test_fixture_rows_and_t_sensor(self):
        rows = hwinfo_vsb.load_fixture(FIXTURE)
        self.assertEqual(len(rows), 371)
        data = hwinfo_vsb.rows_to_dict(rows)
        self.assertEqual(data[TS_KEY], (32.0, "°C"))
        self.assertEqual(data["Hệ thống: ASUS / Bộ nhớ vật lý được sử dụng"], (20780.0, "MB"))
        # Gia tri van ban ("Không"/"Đúng") khong dua vao dict so.
        self.assertFalse(any(v[0] is None for v in data.values()))
        self.assertNotIn("Hệ thống: ASUS / Bộ nhớ vật lý có sẵn ", data)

    def test_full_fixture_still_has_t_sensor(self):
        data = hwinfo_vsb.rows_to_dict(hwinfo_vsb.load_fixture(FULL_FIXTURE))
        self.assertEqual(data[TS_KEY], (31.0, "°C"))

    def test_localized_numbers(self):
        self.assertEqual(hwinfo_vsb.parse_value("251,762,738 °C"), (251762738.0, "°C"))
        self.assertEqual(hwinfo_vsb.parse_value("1,285 V"), (1.285, "V"))
        self.assertEqual(hwinfo_vsb.parse_value("1.285 V"), (1.285, "V"))
        self.assertEqual(hwinfo_vsb.parse_value("31,5 °C"), (31.5, "°C"))
        self.assertEqual(hwinfo_vsb.parse_value("1,343 RPM"), (1343.0, "RPM"))
        self.assertEqual(hwinfo_vsb.parse_value("Không"), (None, ""))

    def test_rows_with_vietnamese_decimal_and_thousands(self):
        rows = [
            {"sensor": "Bo mạch", "label": "T_Sensor", "value": "31,5 °C", "value_raw": "31.5"},
            {"sensor": "Bo mạch", "label": "Vcore", "value": "1,285 V", "value_raw": "1,285"},
            {"sensor": "Bo mạch", "label": "Rác", "value": "251,762,738 °C", "value_raw": "251,762,738"},
        ]
        data = hwinfo_vsb.rows_to_dict(rows)
        self.assertEqual(data["Bo mạch / T_Sensor"], (31.5, "°C"))
        self.assertEqual(data["Bo mạch / Vcore"], (1.285, "V"))
        self.assertEqual(data["Bo mạch / Rác"], (251762738.0, "°C"))

    def test_empty_rows_and_text_skipped(self):
        self.assertEqual(hwinfo_vsb.rows_to_dict([]), {})
        rows = [{"sensor": "X", "label": "Y", "value": "Không", "value_raw": "Không"}]
        self.assertEqual(hwinfo_vsb.rows_to_dict(rows), {})


def leak_buffer(pressure=-16, pmin=0x7FFF, ptarget=100, pmax=200,
                temp1=2500, temp2=0, pump=2800, flow=450,
                reservoir=1000, filled=800):
    buf = bytearray(512)
    buf[0] = 1
    struct.pack_into(">H", buf, 285, int(pressure) & 0xFFFF)
    struct.pack_into(">H", buf, 291, pmin)
    struct.pack_into(">H", buf, 293, ptarget)
    struct.pack_into(">H", buf, 295, pmax)
    struct.pack_into(">H", buf, 265, temp1)
    struct.pack_into(">H", buf, 287, temp2)
    struct.pack_into(">H", buf, 101, pump)
    struct.pack_into(">H", buf, 111, flow)
    struct.pack_into(">H", buf, 311, filled)
    struct.pack_into(">H", buf, 313, reservoir)
    return bytes(buf)


class TestLeakshield(unittest.TestCase):
    def test_decode_sample_buffer(self):
        out = aqua_leakshield.decode_report(leak_buffer())
        self.assertEqual(out["pressure_mbar"], -1.6)
        self.assertIsNone(out["pressure_min"])
        self.assertEqual(out["pressure_target"], 10.0)
        self.assertEqual(out["pressure_max"], 20.0)
        self.assertEqual(out["temp1"], 25.0)
        self.assertIsNone(out["temp2"])           # raw 0 = khong gan cam bien
        self.assertEqual(out["pump_rpm"], 2800.0)
        self.assertEqual(out["flow_lh"], 45.0)
        self.assertEqual(out["reservoir_ml"], 1000.0)
        self.assertEqual(out["filled_ml"], 800.0)

    def test_no_data_markers(self):
        buf = leak_buffer(
            pressure=0x7FFF, pmin=0x7FFF, ptarget=0x7FFF, pmax=0x7FFF,
            temp1=0x7FFF, temp2=0, pump=0, flow=0x7FFF,
            reservoir=0x7FFF, filled=0x7FFF,
        )
        out = aqua_leakshield.decode_report(buf)
        for key in aqua_leakshield._VALUE_FIELDS:
            self.assertIsNone(out[key], key)

    def test_short_or_empty_buffer_does_not_crash(self):
        for buf in (b"", b"\x01\x02"):
            out = aqua_leakshield.decode_report(buf)
            self.assertEqual(set(out), set(aqua_leakshield._VALUE_FIELDS))
            self.assertTrue(all(v is None for v in out.values()))

    def test_snapshot_initial_disconnected(self):
        reader = aqua_leakshield.LeakshieldReader(log=lambda _m: None)
        snap = reader.snapshot()
        self.assertFalse(snap["connected"])
        for key in aqua_leakshield._VALUE_FIELDS:
            self.assertIn(key, snap)
            self.assertIsNone(snap[key])
        self.assertIn("ts", snap)


class TestWaterCfg(unittest.TestCase):
    def test_fill_cfg_defaults_and_clamp(self):
        cfg = {}
        w = water_cfg.fill_cfg(cfg)
        self.assertEqual(w, {"source": "auto", "alarm_temp": 40.0, "alarm_pressure_mbar": None})
        cfg = {"water": {"source": " [HWiNFO-REG] A / T_Sensor ", "alarm_temp": 100, "alarm_pressure_mbar": 999}}
        w = water_cfg.fill_cfg(cfg)
        self.assertEqual(w["source"], "[HWiNFO-REG] A / T_Sensor")
        self.assertEqual(w["alarm_temp"], 70.0)
        self.assertEqual(w["alarm_pressure_mbar"], 600.0)

    def test_default_curve(self):
        curve = water_cfg.default_curve()
        self.assertTrue(curve["ok"])
        self.assertEqual(curve["points"], WATER_POINTS)
        self.assertEqual(curve["hyst"], 1.0)

    def test_alarm_thresholds(self):
        w = {"source": "auto", "alarm_temp": 40.0, "alarm_pressure_mbar": None}
        self.assertIsNone(water_cfg.evaluate_alarm(40.0, -1.6, w))
        self.assertEqual(water_cfg.evaluate_alarm(40.1, -1.6, w)["type"], "temp")
        self.assertIsNone(water_cfg.evaluate_alarm(30.0, -1.6, w))
        w2 = {"source": "auto", "alarm_temp": 40.0, "alarm_pressure_mbar": -50.0}
        self.assertEqual(water_cfg.evaluate_alarm(30.0, -55.0, w2)["type"], "pressure")
        self.assertIsNone(water_cfg.evaluate_alarm(30.0, -40.0, w2))
        self.assertEqual(water_cfg.evaluate_alarm(45.0, -60.0, w2)["type"], "temp")


class TestWaterSensors(unittest.TestCase):
    def test_pick_temp_water(self):
        self.assertEqual(fan_mb.pick_temp("water", {"water": 31.5, "cpu": 70.0}), 31.5)
        self.assertIsNone(fan_mb.pick_temp("water", {"cpu": 70.0}))
        self.assertIsNone(fan_mb.pick_temp("water", {}))

    def test_pick_temp_max_still_cpu_gpu(self):
        self.assertEqual(fan_mb.pick_temp("max", {"water": 31.0, "cpu": 70.0, "gpu": 60.0}), 70.0)
        self.assertEqual(fan_mb.pick_temp("max", {"water": 31.0, "gpu": 60.0}), 60.0)
        self.assertIsNone(fan_mb.pick_temp("max", {"water": 31.0}))

    def test_fill_cfg_keeps_water_source(self):
        cfg = {"mb_fan": {"channels": {"0": {"mode": "curve", "source": "water"}}}}
        fc = fan_mb.fill_cfg(cfg)
        self.assertEqual(fc["channels"]["0"]["source"], "water")
        self.assertIn(("water", "Nước làm mát (T_Sensor)"), fan_mb.SOURCES)

    def test_find_water_key_auto_and_custom(self):
        data = {
            "[HWiNFO-REG] ASUS X870E / Vcore": (1.2, "V"),
            "[HWiNFO-REG] ASUS X870E / T_Sensor": (31.0, "°C"),
            "[Tự đọc] CPU / Package": (55.0, "°C"),
            RL.VIRTUAL_WATER: (99.0, "°C"),
        }
        self.assertEqual(RL.find_water_key(data, "auto"), "[HWiNFO-REG] ASUS X870E / T_Sensor")
        self.assertEqual(RL.find_water_key(data, "[Tự đọc] CPU / Package"), "[Tự đọc] CPU / Package")
        self.assertIsNone(RL.find_water_key(data, "không có"))
        self.assertIsNone(RL.find_water_key({}, "auto"))

    def test_sensorhub_adds_registry_virtual_and_leakshield(self):
        from unittest import mock
        reg = {
            "ASUS X870E / Vcore": (1.2, "V"),
            "ASUS X870E / T_Sensor": (31.0, "°C"),
        }
        snap = {
            "connected": True, "pressure_mbar": -1.6, "pressure_min": None,
            "pressure_target": None, "pressure_max": None, "temp1": None,
            "temp2": None, "pump_rpm": None, "flow_lh": None,
            "reservoir_ml": None, "filled_ml": None, "ts": 1.0,
        }
        fake_reader = mock.Mock()
        fake_reader.start.return_value = fake_reader
        fake_reader.snapshot.return_value = snap
        with mock.patch.object(RL.hwinfo_vsb, "read", return_value=reg), \
                mock.patch.object(RL.aqua_leakshield, "shared", return_value=fake_reader):
            hub = RL.SensorHub("none", log=lambda _m: None, water_source="auto")
            data = hub.read()
        self.assertEqual(data["[HWiNFO-REG] ASUS X870E / T_Sensor"], (31.0, "°C"))
        self.assertEqual(data[RL.VIRTUAL_WATER], (31.0, "°C"))
        self.assertEqual(data["[LEAKSHIELD] Áp suất"], (-1.6, "mbar"))
        self.assertNotIn("[LEAKSHIELD] Nhiệt độ 1", data)

    def test_sensorhub_water_source_custom(self):
        from unittest import mock
        reg = {
            "ASUS X870E / T_Sensor": (31.0, "°C"),
            "ASUS X870E / Vcore": (1.2, "V"),
            "[Tự đọc] CPU / Package": (55.0, "°C"),
        }
        fake_reader = mock.Mock()
        fake_reader.start.return_value = fake_reader
        fake_reader.snapshot.return_value = aqua_leakshield.empty_snapshot(False)
        key = "[HWiNFO-REG] ASUS X870E / T_Sensor"
        with mock.patch.object(RL.hwinfo_vsb, "read", return_value=reg), \
                mock.patch.object(RL.aqua_leakshield, "shared", return_value=fake_reader):
            hub = RL.SensorHub("none", log=lambda _m: None,
                               water_source=lambda: "[HWiNFO-REG] ASUS X870E / Vcore")
            self.assertEqual(hub.read()[RL.VIRTUAL_WATER][0], 1.2)
            hub.water_source = lambda: key
            self.assertEqual(hub.read()[RL.VIRTUAL_WATER][0], 31.0)

    def test_leakshield_hub_keys(self):
        snap = aqua_leakshield.empty_snapshot(True)
        snap.update({"pressure_mbar": -1.6, "pump_rpm": 2800.0, "temp1": 28.5})
        keys = RL.leakshield_keys(snap)
        self.assertEqual(keys["[LEAKSHIELD] Áp suất"], (-1.6, "mbar"))
        self.assertEqual(keys["[LEAKSHIELD] Tốc độ bơm"], (2800.0, "RPM"))
        self.assertEqual(keys["[LEAKSHIELD] Nhiệt độ 1"], (28.5, "°C"))
        self.assertNotIn("[LEAKSHIELD] Nhiệt độ 2", keys)
        self.assertEqual(RL.leakshield_keys(aqua_leakshield.empty_snapshot(False)), {})

    def test_turzx_new_water_sources(self):
        for key, unit in (("leak_pressure", "mbar"), ("leak_temp1", "°C"),
                          ("leak_temp2", "°C"), ("leak_flow", "l/h"), ("leak_pump", "RPM")):
            _label, u, group = TS.source_meta(key)
            self.assertEqual(u, unit, key)
            self.assertEqual(group, "Nước", key)

    def test_turzx_datafeed_water_from_virtual_and_leakshield(self):
        class Hub:
            def read(self):
                return {
                    "[Tổng hợp] Nhiệt nước làm mát": (31.5, "°C"),
                    "[Tổng hợp] CPU Package (Tctl/Tdie)": (55.0, "°C"),
                    "[LEAKSHIELD] Áp suất": (215.0, "mbar"),
                    "[LEAKSHIELD] Áp suất thấp nhất": (100.0, "mbar"),
                    "[LEAKSHIELD] Nhiệt độ 1": (28.0, "°C"),
                    "[LEAKSHIELD] Nhiệt độ 2": (29.5, "°C"),
                    "[LEAKSHIELD] Lưu lượng": (55.5, "l/h"),
                    "[LEAKSHIELD] Tốc độ bơm": (4100.0, "RPM"),
                }

        class Ctrl:
            _gpu_sample = {}
            _fan_snap = []
            _cpu_temp = None
            _cpu_clock = None
            cfg = {"turzx": {}}
            applied = {}

            def _get_hub(self):
                return Hub()

            def _ssd_reader(self):
                return None

        data, _reg = TS.DataFeed(Ctrl()).build(now=1.0)
        self.assertEqual(data["water_temp"], 31.5)
        self.assertEqual(data["leak_pressure"], 215.0)
        self.assertEqual(data["leak_temp1"], 28.0)
        self.assertEqual(data["leak_temp2"], 29.5)
        self.assertEqual(data["leak_flow"], 55.5)
        self.assertEqual(data["leak_pump"], 4100.0)
        self.assertEqual(data["water_flow"], 55.5)
        self.assertEqual(data["pump_rpm"], 4100.0)


class FakeFanCtrl:
    def __init__(self):
        self.is_open = True
        self._touched = set()
        self.calls = []
        self.event = threading.Event()
        self.pwm = 30.0

    def open(self, reprobe=False):
        self.is_open = True
        return "Fake SuperIO", 1

    def snapshot(self):
        return [{"id": "0", "idx": 0, "hw_name": "Fake Fan", "rpm": 1200.0,
                 "pwm": self.pwm, "ctrl_mode": "Software", "has_ctrl": True}]

    def set_pwm(self, idx, pct):
        self.calls.append((int(idx), pct))
        self.pwm = float(pct)
        self.event.set()
        return True

    def set_bios(self, idx):
        self._touched.discard(int(idx))
        return True

    def restore_all_bios(self, only_touched=False):
        pass

    def close(self, restore_bios=True):
        pass


def fan_cfg(mode="curve", pump=False, min_pct=30):
    return fan_mb.fill_cfg({
        "mb_fan": {
            "channels": {
                "0": {
                    "mode": mode,
                    "source": "water",
                    "pump": pump,
                    "min_pct": min_pct,
                    "points": WATER_POINTS,
                    "hyst": 1.0,
                }
            }
        }
    })


class TestFanWater(unittest.TestCase):
    def wait_call(self, ctrl, timeout=4.0):
        self.assertTrue(ctrl.event.wait(timeout), "FanRunner khong ghi PWM")
        ctrl.event.clear()

    def test_temp_alarm_pushes_water_curve_to_100(self):
        ctrl = FakeFanCtrl()
        cfg = fan_cfg()
        logs = []
        runner = fan_mb.FanRunner(
            ctrl, lambda: cfg, lambda: {"water": 45.0}, log=logs.append,
            water_alarm=lambda: True,
        )
        try:
            runner.start()
            self.wait_call(ctrl)
            self.assertIn((0, 100), ctrl.calls)
        finally:
            runner.stop(restore_bios=False)

    def test_missing_water_keeps_safe_level(self):
        # Chua co lan ghi truoc -> muc an toan 50%.
        ctrl = FakeFanCtrl()
        cfg = fan_cfg(mode="curve", pump=True, min_pct=30)
        logs = []
        runner = fan_mb.FanRunner(
            ctrl, lambda: cfg, lambda: {}, log=logs.append,
            water_alarm=lambda: False,
        )
        try:
            runner.start()
            self.wait_call(ctrl)
            self.assertIn((0, 50), ctrl.calls)
            self.assertTrue(any("chưa có nhiệt độ nước" in m for m in logs))
        finally:
            runner.stop(restore_bios=False)

    def test_missing_water_keeps_last_level_and_logs_recovery(self):
        ctrl = FakeFanCtrl()
        cfg = fan_cfg(mode="curve", pump=True, min_pct=30)
        logs = []
        temps = {}
        runner = fan_mb.FanRunner(
            ctrl, lambda: cfg, lambda: dict(temps), log=logs.append,
            water_alarm=lambda: False,
        )
        runner._last_sent[0] = 72
        ctrl.pwm = 72.0
        try:
            runner.start()
            self.wait_call(ctrl)
            self.assertIn((0, 72), ctrl.calls)
            self.assertTrue(any("chưa có nhiệt độ nước" in m for m in logs))
            temps["water"] = 40.0
            runner.apply_now()
            self.wait_call(ctrl)
            self.assertIn((0, 100), ctrl.calls)
            self.assertTrue(any("đã có lại nhiệt độ nước" in m for m in logs))
        finally:
            runner.stop(restore_bios=False)

    def test_water_alert_clears_to_none_and_returns_to_curve(self):
        ctrl = FakeFanCtrl()
        cfg = fan_cfg()
        temps = {"water": 28.0}
        alarm = [True]
        runner = fan_mb.FanRunner(
            ctrl, lambda: cfg, lambda: dict(temps), log=lambda _m: None,
            water_alarm=lambda: alarm[0],
        )
        try:
            runner.start()
            self.wait_call(ctrl)
            self.assertIn((0, 100), ctrl.calls)
            alarm[0] = False
            runner.apply_now()
            self.wait_call(ctrl)
            self.assertIn((0, 30), ctrl.calls)
        finally:
            runner.stop(restore_bios=False)


if __name__ == "__main__":
    unittest.main()
