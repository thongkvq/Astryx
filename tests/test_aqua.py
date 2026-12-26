"""Test backend Aqua Computer (D5 NEXT + LEAKSHIELD) - khong can thiet bi that.

Dung HID gia giu feature report, tu kiem CRC moi lan ghi va ghi lai thu tu
lenh. Thoi gian mo phong bang ham sleep tiem vao, test khong cho that.
"""

from __future__ import annotations

import copy
import inspect
import math
import os
import re
import struct
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import aqua_ctl as A
import aqua_d5next
import aqua_leakshield
import astryx_api


# ---------------------------------------------------------------- HID gia --
class _FakeHandle:
    def __init__(self, fake_hid):
        self.hid = fake_hid
        self.dev = None

    def open_path(self, path):
        for dev in self.hid.devs.values():
            if dev.path == path:
                self.dev = dev
                dev.opens += 1
                return
        raise OSError("khong co path")

    def close(self):
        if self.dev is not None:
            self.dev.closes += 1

    def get_feature_report(self, rid, length):
        dev = self.dev
        dev.log.append(("get", rid, length))
        if dev.raise_gets > 0:
            dev.raise_gets -= 1
            raise OSError("get_feature_report loi")
        if dev.fail_gets > 0:
            dev.fail_gets -= 1
            return []
        rep = bytes(dev.report)
        if dev.corrupt_gets > 0:
            dev.corrupt_gets -= 1
            rep = rep[:-1] + bytes([rep[-1] ^ 0xFF])
        return list(rep)

    def send_feature_report(self, data):
        data = bytes(data)
        dev = self.dev
        dev.log.append(("send_feature", data))
        if data == A.SAVE_REPORT:
            dev.saves += 1
            return len(data)
        if len(data) != dev.length:
            dev.bad_writes += 1
            return -1
        if data[0] != A.CFG_REPORT_ID or not A.report_crc_ok(data):
            dev.crc_errors += 1
            return -1
        dev.cfg_writes += 1
        if not dev.drop_write:
            dev.report = bytearray(data)
        return len(data)

    def write(self, data):
        data = bytes(data)
        dev = self.dev
        dev.log.append(("write", data))
        if data == A.SAVE_REPORT:
            dev.save_writes += 1
            if dev.fail_after_save:
                dev.fail_gets = max(dev.fail_gets, dev.fail_after_save)
                dev.fail_after_save = 0
            return len(data)
        dev.bad_writes += 1
        return -1

    def read(self, size, timeout=None):
        dev = self.dev
        dev.log.append(("read", size))
        if dev.input_report:
            return list(dev.input_report)
        return []


class _FakeDevice:
    def __init__(self, path, length, report, input_report=b""):
        self.path = path
        self.length = length
        self.report = bytearray(report)
        self.input_report = bytes(input_report)
        self.log = []
        self.opens = 0
        self.closes = 0
        self.saves = 0             # save qua send_feature_report
        self.save_writes = 0       # save qua write (output report)
        self.cfg_writes = 0
        self.crc_errors = 0
        self.bad_writes = 0
        self.fail_gets = 0
        self.corrupt_gets = 0
        self.raise_gets = 0
        self.drop_write = False    # ghi nhung thiet bi khong nhan
        self.fail_after_save = 0

    # tieu chi loc lenh theo loai
    def ops(self):
        return [entry[0] for entry in self.log]

    def writes(self):
        return [entry for entry in self.log if entry[0] in ("send_feature", "write")]


class _FakeHid:
    def __init__(self, devs):
        self.devs = dict(devs)

    def enumerate(self, vid, pid):
        if vid != A.VID:
            return []
        dev = self.devs.get(pid)
        if dev is None:
            return []
        return [{"path": dev.path, "interface_number": A.INTERFACE,
                 "usage_page": A.USAGE_PAGE, "vendor_id": vid, "product_id": pid}]

    def device(self):
        return _FakeHandle(self)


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
    # bom
    base = A.CH_BASE["pump"]
    r[base] = 0                             # manual
    _put(r, base + 1, 7000)                 # 70 %
    _put(r, base + 3, 0)                    # nguon nhiet 0
    for i in range(16):
        _put(r, base + 0x15 + 2 * i, (20 + i) * 100)
        _put(r, base + 0x35 + 2 * i, (30 + i * 2) * 100)
    _put(r, 0x39, 2000)                     # min 20
    _put(r, 0x3B, int(round(pump_max * 100)))
    _put(r, 0x3D, 10000)                    # du phong 100
    # quat
    base = A.CH_BASE["fan"]
    r[base] = 0
    _put(r, base + 1, 6000)                 # 60 %
    _put(r, base + 3, 1)
    for i in range(16):
        _put(r, base + 0x15 + 2 * i, (20 + i) * 100)
        _put(r, base + 0x35 + 2 * i, i * 500)
    _put(r, 0x30, 0)
    _put(r, 0x32, 10000)
    _put(r, 0x34, 10000)
    # den
    r[237] = 191                            # ~75 %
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
    r[571] = 128                            # ~50 %
    r[573] = 0x01                           # bat, bit 0x02 = 0
    ring = A.encode_rgb_block(bytearray(67), "leak", _rgb("rainbow"))
    r[A.RGB_OFF[("leak", "ring")]:A.RGB_OFF[("leak", "ring")] + 67] = ring
    A.set_report_crc(r)
    return r


def make_input_d5():
    buf = bytearray(162)
    buf[0] = 1
    _put(buf, 0x0D, 1027)
    struct.pack_into(">I", buf, 0x18, 488)
    _put(buf, 0x37, 1163)                   # V12
    _put(buf, 0x39, 460)                    # V5
    _put(buf, 0x57, 2838)                   # nuoc
    _put(buf, 0x59, 0)                      # luu luong = khong co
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
    struct.pack_into(">H", buf, 285, 1000)   # pressure 100.0
    struct.pack_into(">H", buf, 265, 2500)   # temp1 25.0
    struct.pack_into(">h", buf, 285, 1000)
    struct.pack_into(">H", buf, 101, 3000)   # pump rpm
    return bytes(buf)


def wait_until(fn, timeout=2.0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if fn():
            return True
        time.sleep(0.01)
    return bool(fn())


def curve(temps=None, pcts=None):
    temps = list(temps) if temps is not None else [20.0 + i * 2 for i in range(16)]
    pcts = list(pcts) if pcts is not None else [20.0 + i * 4 for i in range(16)]
    return [[temps[i], pcts[i]] for i in range(16)]


class Fixture:
    def __init__(self, testcase, pump_max=85.0, with_leak=True):
        self.tmp = tempfile.TemporaryDirectory()
        testcase.addCleanup(self.tmp.cleanup)
        self.logs = []
        self.sleeps = []
        self.d5 = _FakeDevice("fake-d5", 809, make_d5_report(pump_max),
                              make_input_d5())
        devs = {A.D5_PID: self.d5}
        self.leak = None
        if with_leak:
            self.leak = _FakeDevice("fake-leak", 750, make_leak_report(),
                                    make_input_leak())
            devs[A.LEAK_PID] = self.leak
        self.hid = _FakeHid(devs)
        self.mgr = A.AquaManager(log=self.logs.append, hid=self.hid,
                                 sleep=self.sleeps.append,
                                 config_dir=self.tmp.name)
        self.backup_d5 = os.path.join(self.tmp.name, "aqua_backup",
                                      "d5next_original.bin")
        self.backup_leak = os.path.join(self.tmp.name, "aqua_backup",
                                        "leakshield_original.bin")


class TestCrc(unittest.TestCase):
    def test_crc16_usb_vector(self):
        self.assertEqual(A.crc16_usb(b"123456789"), 0xB4C8)
        self.assertNotEqual(A.crc16_usb(b"123456780"), 0xB4C8)

    def test_report_crc(self):
        r = make_d5_report()
        self.assertTrue(A.report_crc_ok(r))
        bad = bytearray(r)
        bad[-1] ^= 0x01
        self.assertFalse(A.report_crc_ok(bad))


class TestD5Reader(unittest.TestCase):
    def test_decode_report(self):
        vals = aqua_d5next.decode_report(make_input_d5())
        self.assertEqual(vals["firmware"], 1027)
        self.assertEqual(vals["power_cycles"], 488)
        self.assertEqual(vals["v12"], 11.63)
        self.assertEqual(vals["v5"], 4.6)
        self.assertEqual(vals["coolant"], 28.38)
        self.assertIsNone(vals["flow_lh"])
        self.assertEqual(vals["pump"], {"pct": 70.0, "rpm": 4046,
                                        "watt": 14.31, "ma": 1231, "volt": 11.6})
        self.assertEqual(vals["fan"], {"pct": 70.0, "rpm": 0,
                                       "watt": 0.0, "ma": 0, "volt": 11.6})

    def test_flow_values(self):
        buf = bytearray(make_input_d5())
        _put(buf, 0x59, 125)                # 12.5 l/h
        self.assertEqual(aqua_d5next.decode_report(buf)["flow_lh"], 12.5)
        _put(buf, 0x59, 0x7FFF)
        self.assertIsNone(aqua_d5next.decode_report(buf)["flow_lh"])
        _put(buf, 0x59, 0)
        self.assertIsNone(aqua_d5next.decode_report(buf)["flow_lh"])

    def test_only_accept_report_id_1_and_enough_length(self):
        buf = make_input_d5()
        self.assertTrue(aqua_d5next.valid_report(buf))
        wrong = bytearray(buf)
        wrong[0] = 2
        self.assertFalse(aqua_d5next.valid_report(wrong))
        self.assertIsNone(aqua_d5next.decode_report(wrong)["coolant"])
        self.assertIsNone(aqua_d5next.decode_report(buf[:161])["coolant"])
        self.assertFalse(aqua_d5next.valid_report(b""))


class TestInfo(unittest.TestCase):
    def test_info_structure_and_cache(self):
        fx = Fixture(self)
        res = fx.mgr.info()
        self.assertTrue(res["ok"])
        self.assertEqual(set(res), {"ok", "live", "d5", "leak", "limits", "effects"})
        self.assertEqual(res["limits"], {"pump_min": 20.0, "curve_points": 16,
                                         "curve_temp_min": 10.0,
                                         "curve_temp_max": 60.0})
        self.assertEqual(len(res["effects"]), 14)
        self.assertTrue(res["live"]["d5"]["connected"] is False)
        self.assertTrue(res["live"]["leak"]["connected"] is False)
        self.assertIs(res["live"]["aquasuite"], False)

        d5 = res["d5"]
        self.assertTrue(d5["ok"])
        self.assertIsNone(d5["error"])
        self.assertIsNone(d5["backup"])
        self.assertEqual(d5["pump"]["mode"], "manual")
        self.assertEqual(d5["pump"]["mode_raw"], 0)
        self.assertEqual(d5["pump"]["pct"], 70.0)
        self.assertEqual(d5["pump"]["min"], 20.0)
        self.assertEqual(d5["pump"]["max"], 85.0)
        self.assertEqual(d5["pump"]["fallback"], 100.0)
        self.assertEqual(d5["pump"]["temp_source"], 0)
        self.assertEqual(len(d5["pump"]["curve"]), 16)
        self.assertEqual(d5["pump"]["curve"][0], [20.0, 30.0])
        self.assertEqual(d5["fan"]["pct"], 60.0)
        self.assertEqual(d5["fan"]["max"], 100.0)
        self.assertEqual(d5["fan"]["temp_source"], 1)
        self.assertEqual(d5["light"], {"brightness": 75, "on": True})
        ring = d5["rgb"]["ring"]
        self.assertEqual(ring["effect"], "breathing")
        self.assertEqual(ring["effect_raw"], 0x02)
        self.assertEqual(ring["colors"], ["#ff0000"])
        self.assertEqual(ring["params"], {"speed": 60, "intensity": 80,
                                          "delay_max": 5, "delay_min": 20})
        self.assertEqual(ring["flags"], {})
        header = d5["rgb"]["header"]
        self.assertEqual(header["effect"], "single")
        self.assertEqual(header["colors"], ["#0000ff"])
        self.assertEqual(header["flags"], {})

        leak = res["leak"]
        self.assertTrue(leak["ok"])
        self.assertIsNone(leak["backup"])
        self.assertEqual(leak["light"], {"brightness": 50, "on": True})
        lring = leak["rgb"]["ring"]
        self.assertEqual(lring["effect"], "rainbow")
        self.assertEqual(lring["colors"], [])
        self.assertEqual(lring["params"], {"speed": 50, "range": 100})
        self.assertEqual(lring["flags"], {"reverse": False})

        # Cache: lan sau khong doc feature report; refresh=True doc lai.
        fx.d5.log.clear()
        fx.leak.log.clear()
        res2 = fx.mgr.info()
        self.assertTrue(res2["d5"]["ok"])
        self.assertEqual(fx.d5.log, [])
        self.assertEqual(fx.leak.log, [])
        fx.mgr.info(refresh=True)
        self.assertTrue(any(e[0] == "get" for e in fx.d5.log))
        self.assertTrue(any(e[0] == "get" for e in fx.leak.log))

    def test_info_no_writes_and_one_device_error(self):
        fx = Fixture(self)
        fx.mgr.info(refresh=True)
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])
        self.assertFalse(os.path.exists(fx.backup_d5))
        self.assertFalse(os.path.exists(fx.backup_leak))

        fx.hid.devs.pop(A.LEAK_PID)
        res = fx.mgr.info(refresh=True)
        self.assertTrue(res["d5"]["ok"])
        self.assertFalse(res["leak"]["ok"])
        self.assertIn("LEAKSHIELD", res["leak"]["error"])
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.d5.crc_errors, 0)

    def test_info_unknown_effect(self):
        fx = Fixture(self)
        rep = bytearray(fx.d5.report)
        rep[A.RGB_OFF[("d5", "ring")]] = 0x7F
        A.set_report_crc(rep)
        fx.d5.report = rep
        fx.leak.report[573] = 0x03          # tat (bit 0x02)
        A.set_report_crc(fx.leak.report)
        res = fx.mgr.info(refresh=True)
        ring = res["d5"]["rgb"]["ring"]
        self.assertIsNone(ring["effect"])
        self.assertEqual(ring["effect_raw"], 0x7F)
        self.assertEqual(ring["colors"], [])
        self.assertEqual(res["leak"]["light"], {"brightness": 50, "on": False})

    def test_init_and_readers_issue_no_writes(self):
        fx = Fixture(self)
        d5_reader = aqua_d5next.D5NextReader(log=lambda _m: None)
        leak_reader = aqua_leakshield.LeakshieldReader(log=lambda _m: None)
        self.assertEqual(fx.d5.log, [])
        self.assertEqual(fx.leak.log, [])
        self.assertIsNone(d5_reader.snapshot().get("coolant"))

        with mock.patch.dict(sys.modules, {"hid": fx.hid}):
            d5_reader.start()
            leak_reader.start()
            try:
                ok = wait_until(
                    lambda: d5_reader.snapshot()["connected"]
                    and leak_reader.snapshot()["connected"], 2.0)
                self.assertTrue(ok)
                d5 = d5_reader.snapshot()
                self.assertEqual(d5["coolant"], 28.38)
                self.assertEqual(d5["pump"]["rpm"], 4046)
                self.assertIsNone(d5["flow_lh"])
                leak = leak_reader.snapshot()
                self.assertEqual(leak["pressure_mbar"], 100.0)
                self.assertEqual(leak["temp1"], 25.0)
            finally:
                d5_reader.stop()
                leak_reader.stop()
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])
        self.assertTrue(any(e[0] == "read" for e in fx.d5.log))
        self.assertTrue(any(e[0] == "read" for e in fx.leak.log))

        fx.mgr.info(refresh=True)
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])
        self.assertEqual(fx.d5.crc_errors, 0)
        self.assertEqual(fx.leak.crc_errors, 0)


class TestWriteProcedure(unittest.TestCase):
    def test_save_d5_feature_leak_write(self):
        fx = Fixture(self)
        res = fx.mgr.set_light("d5", {"brightness": 50})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.d5.ops(), ["get", "send_feature", "send_feature", "get"])
        self.assertEqual(fx.d5.save_writes, 0)
        self.assertEqual(fx.d5.saves, 1)
        self.assertEqual(fx.d5.writes()[1][1], A.SAVE_REPORT)
        self.assertEqual(fx.d5.crc_errors, 0)
        self.assertEqual(fx.leak.log, [])
        self.assertTrue(A.report_crc_ok(bytes(fx.d5.report)))

        res = fx.mgr.set_light("leak", {"brightness": 40})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.leak.ops(), ["get", "send_feature", "write", "get"])
        self.assertEqual(fx.leak.save_writes, 1)
        self.assertEqual(fx.leak.saves, 0)
        self.assertEqual(fx.leak.writes()[1][1], A.SAVE_REPORT)
        self.assertEqual(fx.leak.crc_errors, 0)
        self.assertTrue(res["leak"]["ok"])
        self.assertNotIn("d5", res)

    def test_wrong_crc_never_writes(self):
        fx = Fixture(self)
        fx.d5.corrupt_gets = 100
        res = fx.mgr.set_light("d5", {"on": False})
        self.assertFalse(res["ok"])
        self.assertIn("CRC", res["error"])
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual([e[0] for e in fx.d5.log], ["get"] * 5)
        self.assertFalse(os.path.exists(fx.backup_d5))
        # 4 lan thu lai dung 100/200/300/400 ms
        self.assertEqual(fx.sleeps, [0.1, 0.2, 0.3, 0.4])

        fx.sleeps.clear()
        fx.leak.corrupt_gets = 100
        res = fx.mgr.set_light("leak", {"on": False})
        self.assertFalse(res["ok"])
        self.assertEqual(fx.leak.writes(), [])
        self.assertEqual(fx.sleeps, [0.1, 0.2, 0.3, 0.4])

    def test_patch_only_changes_region(self):
        fx = Fixture(self)
        before = bytes(fx.d5.report)
        res = fx.mgr.set_light("d5", {"brightness": 50})
        self.assertTrue(res["ok"])
        after = bytes(fx.d5.report)
        changed = {i for i in range(len(before)) if before[i] != after[i]}
        self.assertEqual(changed, {237, 807, 808})
        for i in range(len(before)):
            if i not in changed:
                self.assertEqual(before[i], after[i])

        # Vung RGB: chi byte trong khoi header va CRC doi.
        before = bytes(fx.d5.report)
        rgb = _rgb("rainbow", colors=[])
        res = fx.mgr.set_rgb("d5", "header", rgb)
        self.assertTrue(res["ok"])
        after = bytes(fx.d5.report)
        off = A.RGB_OFF[("d5", "header")]
        allowed = set(range(off, off + 67)) | {807, 808}
        changed = {i for i in range(len(before)) if before[i] != after[i]}
        self.assertTrue(changed <= allowed, sorted(changed - allowed))
        self.assertTrue(changed)
        self.assertEqual(after[:off], before[:off])
        self.assertEqual(after[off + 67:807], before[off + 67:807])
        self.assertEqual(res["d5"]["rgb"]["header"]["effect"], "rainbow")
        self.assertEqual(res["d5"]["rgb"]["ring"], fx.mgr.info()["d5"]["rgb"]["ring"])

        # Den LEAKSHIELD: chi byte 571 va CRC khi doi do sang.
        before = bytes(fx.leak.report)
        res = fx.mgr.set_light("leak", {"brightness": 25})
        self.assertTrue(res["ok"])
        after = bytes(fx.leak.report)
        changed = {i for i in range(len(before)) if before[i] != after[i]}
        self.assertEqual(changed, {571, 748, 749})

    def test_leak_light_keeps_other_bits(self):
        fx = Fixture(self)
        rep = bytearray(fx.leak.report)
        rep[573] = 0xA5                         # bat, giu cac bit khac
        A.set_report_crc(rep)
        fx.leak.report = rep
        res = fx.mgr.set_light("leak", {"on": False})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.leak.report[573], 0xA7)      # bit 0x02 bat = tat
        self.assertFalse(res["leak"]["light"]["on"])
        res = fx.mgr.set_light("leak", {"on": True})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.leak.report[573], 0xA5)
        self.assertTrue(res["leak"]["light"]["on"])
        # D5 bat/tat ghi thang 0x02 / 0x00
        res = fx.mgr.set_light("d5", {"on": False})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.d5.report[239], 0x02)
        res = fx.mgr.set_light("d5", {"on": True})
        self.assertTrue(res["ok"])
        self.assertEqual(fx.d5.report[239], 0x00)

    def test_brightness_roundtrip_0_100(self):
        fx = Fixture(self)
        for pct in range(101):
            res = fx.mgr.set_light("d5", {"brightness": pct, "on": pct % 2 == 0})
            self.assertTrue(res["ok"], (pct, res))
            self.assertEqual(res["d5"]["light"]["brightness"], pct)
            self.assertEqual(res["d5"]["light"]["on"], pct % 2 == 0)
            self.assertEqual(fx.d5.report[237], int(round(pct * 255.0 / 100.0)))
        for pct in range(101):
            res = fx.mgr.set_light("leak", {"brightness": pct})
            self.assertTrue(res["ok"], (pct, res))
            self.assertEqual(res["leak"]["light"]["brightness"], pct)
            self.assertEqual(fx.leak.report[571], int(round(pct * 255.0 / 100.0)))
        self.assertEqual(fx.d5.crc_errors, 0)
        self.assertEqual(fx.leak.crc_errors, 0)

    def test_readback_mismatch(self):
        fx = Fixture(self)
        fx.d5.drop_write = True
        res = fx.mgr.set_light("d5", {"brightness": 10})
        self.assertFalse(res["ok"])
        self.assertEqual(res["error"], "Thiết bị không nhận cấu hình (aquasuite có thể đang ghi đè)")
        self.assertEqual(fx.d5.ops(), ["get", "send_feature", "send_feature", "get"])
        self.assertEqual(fx.d5.report[237], 191)       # thiet bi khong doi
        # backup van duoc tao truoc khi ghi (chi mot lan)
        self.assertTrue(os.path.exists(fx.backup_d5))

    def test_read_retry_twice_then_success(self):
        fx = Fixture(self)
        fx.d5.fail_gets = 2
        res = fx.mgr.set_light("d5", {"brightness": 40})
        self.assertTrue(res["ok"], res)
        ops = fx.d5.ops()
        self.assertEqual(ops[:3], ["get", "get", "get"])
        self.assertIn("send_feature", ops)
        self.assertEqual(fx.sleeps[:2], [0.1, 0.2])
        self.assertEqual(res["d5"]["light"]["brightness"], 40)

    def test_leak_read_first_after_save_fails_then_retry(self):
        fx = Fixture(self)
        fx.leak.fail_after_save = 1
        res = fx.mgr.set_light("leak", {"brightness": 40})
        self.assertTrue(res["ok"], res)
        ops = fx.leak.ops()
        self.assertEqual(ops, ["get", "send_feature", "write", "get", "get"])
        self.assertEqual(fx.leak.fail_gets, 0)
        self.assertEqual(res["leak"]["light"]["brightness"], 40)

        # Exception tu get_feature_report cung duoc thu lai
        fx.leak.raise_gets = 1
        res = fx.mgr.set_light("leak", {"brightness": 41})
        self.assertTrue(res["ok"], res)
        self.assertEqual(res["leak"]["light"]["brightness"], 41)

    def test_backup_only_once_and_restore(self):
        fx = Fixture(self)
        original = copy.deepcopy(fx.d5.report)
        res = fx.mgr.set_light("d5", {"brightness": 10})
        self.assertTrue(res["ok"])
        self.assertTrue(os.path.isfile(fx.backup_d5))
        with open(fx.backup_d5, "rb") as f:
            self.assertEqual(f.read(), bytes(original))
        backup_mtime = os.path.getmtime(fx.backup_d5)
        time.sleep(0.01)
        res = fx.mgr.set_light("d5", {"brightness": 60})
        self.assertTrue(res["ok"])
        with open(fx.backup_d5, "rb") as f:
            self.assertEqual(f.read(), bytes(original))
        self.assertEqual(os.path.getmtime(fx.backup_d5), backup_mtime)
        info = fx.mgr.info()
        self.assertRegex(info["d5"]["backup"], r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$")

        res = fx.mgr.restore("d5")
        self.assertTrue(res["ok"], res)
        self.assertEqual(bytes(fx.d5.report), bytes(original))
        self.assertEqual(fx.d5.crc_errors, 0)
        with open(fx.backup_d5, "rb") as f:
            self.assertEqual(f.read(), bytes(original))      # khong ghi de

    def test_restore_keeps_settings_changed_outside_app(self):
        for device in ("d5", "leak"):
            fx = Fixture(self)
            dev = getattr(fx, device)
            original = bytes(dev.report)
            self.assertTrue(fx.mgr.set_light(device, {"brightness": 10, "on": False})["ok"])
            zone_off = A.RGB_OFF[(device, "ring")]
            other = 60 if device == "d5" else 300       # vung app khong quan ly
            rep = bytearray(dev.report)
            rep[other] ^= 0x5A                          # nhu the aquasuite vua chinh
            A.set_report_crc(rep)
            dev.report = rep
            res = fx.mgr.restore(device)
            self.assertTrue(res["ok"], res)
            self.assertEqual(dev.report[other], original[other] ^ 0x5A)
            self.assertEqual(dev.report[A.BRIGHT_OFF[device]], original[A.BRIGHT_OFF[device]])
            self.assertEqual(dev.report[A.ON_OFF[device]], original[A.ON_OFF[device]])
            self.assertEqual(bytes(dev.report[zone_off:zone_off + 67]),
                             original[zone_off:zone_off + 67])
            self.assertEqual(dev.crc_errors, 0)

    def test_failed_write_drops_cache(self):
        fx = Fixture(self)
        fx.mgr.info()
        fx.d5.drop_write = True
        self.assertFalse(fx.mgr.set_light("d5", {"brightness": 10})["ok"])
        n = len(fx.d5.log)
        fx.mgr.info()
        self.assertGreater(len(fx.d5.log), n)           # phai doc lai that

    def test_restore_rejects_bad_backup(self):
        fx = Fixture(self)
        # chua co backup
        res = fx.mgr.restore("leak")
        self.assertFalse(res["ok"])
        self.assertIn("bản sao lưu", res["error"])
        self.assertEqual(fx.leak.log, [])

        fx.mgr.set_light("leak", {"brightness": 20})
        fx.leak.log.clear()
        with open(fx.backup_leak, "rb") as f:
            content = bytearray(f.read())
        content[-1] ^= 0xFF
        with open(fx.backup_leak, "wb") as f:
            f.write(content)
        res = fx.mgr.restore("leak")
        self.assertFalse(res["ok"])
        self.assertIn("CRC", res["error"])
        self.assertEqual(fx.leak.writes(), [])

        with open(fx.backup_leak, "wb") as f:
            f.write(b"\x03" + b"\x00" * 10)
        res = fx.mgr.restore("leak")
        self.assertFalse(res["ok"])
        self.assertIn("độ dài", res["error"])
        self.assertEqual(fx.leak.writes(), [])


class TestChannel(unittest.TestCase):
    def test_pump_manual_safety_no_write(self):
        fx = Fixture(self, pump_max=85.0)
        res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": 10})
        self.assertFalse(res["ok"])
        self.assertIn("20", res["error"])
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.d5.opens, 0)          # kiem tra tinh xong moi mo
        self.assertFalse(os.path.exists(fx.backup_d5))

        res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": 90})
        self.assertFalse(res["ok"])
        self.assertIn("85", res["error"])
        self.assertEqual(fx.d5.writes(), [])
        self.assertFalse(os.path.exists(fx.backup_d5))
        self.assertEqual([e[0] for e in fx.d5.log], ["get"])

        fx.d5.log.clear()
        for bad in (float("nan"), float("inf"), float("-inf"), True, False,
                    "abc", None, [], {}):
            res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": bad})
            self.assertFalse(res["ok"], bad)
            self.assertIsInstance(res["error"], str)
        self.assertEqual(fx.d5.log, [])            # khong mo thiet bi
        self.assertEqual(fx.d5.writes(), [])

    def test_pump_manual_bounds(self):
        fx = Fixture(self, pump_max=85.0)
        for pct in (20, 20.0, 85, 85.0, "65"):
            res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": pct})
            self.assertTrue(res["ok"], (pct, res))
            self.assertEqual(res["d5"]["pump"]["mode"], "manual")
            self.assertEqual(res["d5"]["pump"]["pct"], float(pct))
        self.assertEqual(fx.d5.crc_errors, 0)
        for pct in (19.99, 85.01, 100.1, -5):
            res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": pct})
            self.assertFalse(res["ok"], pct)

        # min thiet bi > 20: lay max(20, min thiet bi) = 30
        fx2 = Fixture(self, pump_max=85.0)
        rep = bytearray(fx2.d5.report)
        _put(rep, 0x39, 3000)
        A.set_report_crc(rep)
        fx2.d5.report = rep
        fx2.mgr.info(refresh=True)
        res = fx2.mgr.set_channel("pump", {"mode": "manual", "pct": 25})
        self.assertFalse(res["ok"])
        self.assertIn("30", res["error"])
        res = fx2.mgr.set_channel("pump", {"mode": "manual", "pct": 30})
        self.assertTrue(res["ok"])
        self.assertEqual(res["d5"]["pump"]["pct"], 30.0)

    def test_fan_manual_and_errors(self):
        fx = Fixture(self)
        for pct in (0, 0.0, 50, 100):
            res = fx.mgr.set_channel("fan", {"mode": "manual", "pct": pct})
            self.assertTrue(res["ok"], (pct, res))
            self.assertEqual(res["d5"]["fan"]["pct"], float(pct))
        for bad in (-1, 100.01, float("nan"), True, "x"):
            res = fx.mgr.set_channel("fan", {"mode": "manual", "pct": bad})
            self.assertFalse(res["ok"], bad)
        writes_before = len(fx.d5.writes())
        for channel in ("bogus", "", None, "cpu"):
            res = fx.mgr.set_channel(channel, {"mode": "manual", "pct": 50})
            self.assertFalse(res["ok"])
        for patch in ({}, {"mode": "pid"}, {"mode": "other"}, "manual", None):
            res = fx.mgr.set_channel("fan", patch)
            self.assertFalse(res["ok"])
        self.assertEqual(len(fx.d5.writes()), writes_before)

    def test_manual_writes_only_mode_and_pct(self):
        fx = Fixture(self)
        before = bytes(fx.d5.report)
        res = fx.mgr.set_channel("pump", {"mode": "manual", "pct": 50})
        self.assertTrue(res["ok"])
        after = bytes(fx.d5.report)
        base = A.CH_BASE["pump"]
        changed = {i for i in range(len(before)) if before[i] != after[i]}
        allowed = {base, base + 1, base + 2, 807, 808}
        self.assertTrue(changed <= allowed, sorted(changed - allowed))
        self.assertEqual(after[base + 3:base + 0x15], before[base + 3:base + 0x15])
        self.assertEqual(after[0x39:0x40], before[0x39:0x40])
        self.assertEqual(after[base + 0x15:base + 0x55], before[base + 0x15:base + 0x55])
        self.assertEqual(res["d5"]["pump"]["pct"], 50.0)

    def test_curve_valid_writes_region_only(self):
        fx = Fixture(self)
        before = bytes(fx.d5.report)
        c = curve([20.0 + i * 2 for i in range(16)],
                  [20.0 + i * 4 for i in range(16)])
        res = fx.mgr.set_channel("pump", {"mode": "curve", "curve": c})
        self.assertTrue(res["ok"], res)
        after = bytes(fx.d5.report)
        base = A.CH_BASE["pump"]
        changed = {i for i in range(len(before)) if before[i] != after[i]}
        allowed = {base, 807, 808} | set(range(base + 0x15, base + 0x55))
        self.assertTrue(changed <= allowed, sorted(changed - allowed))
        # khong dung nguon nhiet, min/max, du phong, pct thu cong
        self.assertEqual(after[base + 1:base + 0x15], before[base + 1:base + 0x15])
        self.assertEqual(after[0x39:0x40], before[0x39:0x40])
        pump = res["d5"]["pump"]
        self.assertEqual(pump["mode"], "curve")
        self.assertEqual(pump["pct"], 70.0)
        self.assertEqual(pump["temp_source"], 0)
        self.assertEqual(pump["curve"], [[t, p] for t, p in c])
        self.assertEqual(pump["min"], 20.0)
        self.assertEqual(pump["max"], 85.0)
        self.assertEqual(pump["fallback"], 100.0)

    def test_fan_curve(self):
        fx = Fixture(self)
        c = curve(temps=[20.0 + i * 2 for i in range(16)],
                  pcts=[i * 6.0 for i in range(16)])
        res = fx.mgr.set_channel("fan", {"mode": "curve", "curve": c})
        self.assertTrue(res["ok"], res)
        fan = res["d5"]["fan"]
        self.assertEqual(fan["mode"], "curve")
        self.assertEqual(fan["curve"], [[t, p] for t, p in c])
        self.assertEqual(fan["pct"], 60.0)
        self.assertEqual(fan["temp_source"], 1)

    def test_bad_curves_rejected_before_open(self):
        fx = Fixture(self)
        base_pcts = [20.0 + i * 4 for i in range(16)]
        base_temps = [20.0 + i * 2 for i in range(16)]
        bad = []
        bad.append(curve(base_temps, base_pcts)[:15])
        bad.append(curve(base_temps, base_pcts) + [[52.0, 90.0]])
        t = list(base_temps); t[5] = t[4] + 0.05
        bad.append(curve(t, base_pcts))
        t = list(base_temps); t[5] = t[4]
        bad.append(curve(t, base_pcts))
        t = list(base_temps); t[2] = t[3] + 1
        bad.append(curve(t, base_pcts))
        t = list(base_temps); t[0] = 9.9
        bad.append(curve(t, base_pcts))
        t = list(base_temps); t[-1] = 60.1
        bad.append(curve(t, base_pcts))
        p = list(base_pcts); p[7] = p[6] - 1
        bad.append(curve(base_temps, p))
        p = list(base_pcts); p[3] = 100.5
        bad.append(curve(base_temps, p))
        p = list(base_pcts); p[0] = -0.5
        bad.append(curve(base_temps, p))
        p = list(base_pcts); p[0] = 19.0
        bad.append(curve(base_temps, p))
        p = list(base_pcts); p[-1] = 59.0
        bad.append(curve(base_temps, p))
        bad.append("khong phai list")
        bad.append([["a", 20]] * 16)
        bad.append([[float("nan"), 20]] * 16)
        bad.append([[20.0, True]] * 16)
        bad.append([[20.0, 30.0, 40.0]] * 16)
        bad.append([20.0] * 16)
        bad.append([("x", 1)] * 16)

        for idx, c in enumerate(bad):
            fx.d5.log.clear()
            res = fx.mgr.set_channel("pump", {"mode": "curve", "curve": c})
            self.assertFalse(res["ok"], (idx, c, res))
            self.assertEqual(fx.d5.log, [], (idx, fx.d5.log))
            self.assertEqual(fx.d5.opens, 0)
        self.assertEqual(fx.d5.writes(), [])
        self.assertFalse(os.path.exists(fx.backup_d5))


class TestRgb(unittest.TestCase):
    def test_effect_table_meta(self):
        effects = A.effects()
        ids = [e["id"] for e in effects]
        self.assertEqual(ids, ["single", "breathing", "rainbow", "blinking",
                               "colorchange", "sequence", "scanner", "laser",
                               "wave", "colorsequence", "colorshift", "flame",
                               "swiping", "colorswitch"])
        for e in effects:
            self.assertEqual(set(e), {"id", "name", "devices", "colors", "params", "flags"})
            self.assertIsInstance(e["name"], str)
            self.assertTrue(e["name"])
            colors = e["colors"]
            self.assertEqual(set(colors), {"min", "max", "labels", "default"}
                             if colors.get("default") else {"min", "max", "labels"})
            if colors["max"]:
                self.assertEqual(len(colors["labels"]), colors["max"])
            for p in e["params"]:
                self.assertEqual(set(p), {"key", "label", "min", "max", "default"})
                self.assertLessEqual(p["min"], p["default"])
                self.assertLessEqual(p["default"], p["max"])
            for f in e["flags"]:
                self.assertEqual(set(f), {"key", "label", "default"})
                self.assertIsInstance(f["default"], bool)
        cs = effects[-1]
        self.assertEqual(cs["name"], "Đổi màu theo nhiệt nước")
        self.assertEqual(cs["devices"], ["d5"])
        self.assertEqual(cs["colors"]["min"], 2)
        self.assertEqual(cs["colors"]["max"], 6)
        self.assertEqual(len(cs["colors"]["labels"]), 6)
        self.assertEqual([p["key"] for p in cs["params"]],
                         ["limit1", "limit2", "limit3", "limit4", "limit5"])
        for p in cs["params"]:
            self.assertEqual((p["min"], p["max"]), (10, 60))
        self.assertEqual([f["key"] for f in cs["flags"]], ["fade", "blink"])
        rb = effects[2]
        self.assertEqual(rb["id"], "rainbow")
        self.assertEqual(rb["colors"]["min"], 0)
        self.assertEqual(rb["colors"]["max"], 0)
        self.assertEqual(rb["colors"]["labels"], [])
        self.assertNotIn("default", rb["colors"])

    def test_all_effects_encode_decode_roundtrip(self):
        for dev in ("d5", "leak"):
            for e in A.effects():
                if dev not in e["devices"]:
                    continue
                colors = list(e["colors"].get("default", []))
                params = {p["key"]: p["default"] for p in e["params"]}
                if e["id"] == "colorswitch":
                    params = {"limit1": 25}
                flags = {f["key"]: f["default"] for f in e["flags"]}
                rgb = {"effect": e["id"], "colors": colors, "params": params,
                       "flags": flags}
                blk = A.encode_rgb_block(bytearray([0xAA]) * 67, dev, rgb)
                dec = A.decode_rgb_block(blk, dev)
                self.assertEqual(dec["effect"], e["id"], (dev, e["id"]))
                self.assertEqual(dec["effect_raw"], A._EFFECTS[e["id"]]["code"])
                self.assertEqual(dec["colors"], colors, (dev, e["id"]))
                self.assertEqual(dec["params"], params, (dev, e["id"]))
                self.assertEqual(dec["flags"], flags, (dev, e["id"]))
                # cac byte khac trong khoi khong bi dung toi
                used = {A.BLOCK_EFFECT, A.BLOCK_SRC_FLAGS, A.BLOCK_FLAGS,
                        A.BLOCK_SOURCE, A.BLOCK_SOURCE + 1}
                for p in e["params"]:
                    p_spec = next(x for x in A._EFFECTS[e["id"]]["params"]
                                  if x["key"] == p["key"])
                    off = p_spec["offset"]
                    used |= {off, off + 1}
                spec = A._EFFECTS[e["id"]]
                for off in spec["extra"]:
                    used |= {off, off + 1}
                if spec["count"]:
                    off = spec["count"]["offset"]
                    used |= {off, off + 1}
                if e["id"] == "colorswitch":
                    used |= {19, 20, 21, 22, 33, 34}
                for i in range(len(colors)):
                    off = A.COLOR_BASE + 4 * i
                    used |= {off, off + 1, off + 2, off + 3}
                for i in range(67):
                    if i not in used:
                        self.assertEqual(blk[i], 0xAA, (dev, e["id"], i))

    def test_primary_colors_roundtrip(self):
        colors = ["#ff0000", "#00ff00", "#0000ff", "#ffffff", "#000000",
                  "#ffff00", "#00ffff", "#ff00ff"]
        for c in colors:
            blk = A.encode_rgb_block(bytearray(67), "d5",
                                     _rgb("single", colors=[c]))
            self.assertEqual(A.decode_rgb_block(blk, "d5")["colors"], [c])
            blk = A.encode_rgb_block(bytearray(67), "d5",
                                     _rgb("flame", colors=[c, c, c]))
            self.assertEqual(A.decode_rgb_block(blk, "d5")["colors"], [c, c, c])
        # qua lop ghi + doc lai thiet bi
        fx = Fixture(self)
        for c in colors:
            res = fx.mgr.set_rgb("d5", "ring", _rgb("single", colors=[c]))
            self.assertTrue(res["ok"], (c, res))
            self.assertEqual(res["d5"]["rgb"]["ring"]["colors"], [c])
            self.assertEqual(res["d5"]["rgb"]["ring"]["effect"], "single")
        self.assertEqual(fx.d5.crc_errors, 0)

    def test_colorswitch_and_counts(self):
        fx = Fixture(self)
        rgb = {"effect": "colorswitch",
               "colors": ["#00ff00", "#808080", "#ff0000"],
               "params": {"limit1": 25, "limit2": 35},
               "flags": {"fade": True, "blink": False}}
        res = fx.mgr.set_rgb("d5", "ring", rgb)
        self.assertTrue(res["ok"], res)
        ring = res["d5"]["rgb"]["ring"]
        self.assertEqual(ring["effect"], "colorswitch")
        self.assertEqual(ring["colors"], rgb["colors"])
        self.assertEqual(ring["params"], {"limit1": 25, "limit2": 35})
        self.assertEqual(ring["flags"], {"fade": True, "blink": False})
        # +3..4 = 0x0000 (nguon nuoc), +19 = so nguong, +21 = 0, +33 = 100
        off = A.RGB_OFF[("d5", "ring")]
        rep = bytes(fx.d5.report)
        blk = rep[off:off + 67]
        self.assertEqual(blk[3:5], b"\x00\x00")
        self.assertEqual(struct.unpack_from(">H", blk, 19)[0], 2)
        self.assertEqual(struct.unpack_from(">H", blk, 21)[0], 0)
        self.assertEqual(struct.unpack_from(">H", blk, 33)[0], 100)
        self.assertEqual(struct.unpack_from(">H", blk, 23)[0], 25)
        self.assertEqual(struct.unpack_from(">H", blk, 25)[0], 35)

        # blinking: +21 = so mau - 1, nen o 0 + mau o 1..
        rgb = {"effect": "blinking", "colors": ["#000000", "#ff0000"],
               "params": {"speed": 40}, "flags": {"fade_in": True, "fade_out": False}}
        res = fx.mgr.set_rgb("d5", "header", rgb)
        self.assertTrue(res["ok"], res)
        hdr = res["d5"]["rgb"]["header"]
        self.assertEqual(hdr["colors"], rgb["colors"])
        self.assertEqual(hdr["flags"], {"fade_in": True, "fade_out": False})
        off = A.RGB_OFF[("d5", "header")]
        blk = bytes(fx.d5.report)[off:off + 67]
        self.assertEqual(struct.unpack_from(">H", blk, 21)[0], 1)
        # colorsequence +23 = 1, +25 = so mau
        rgb = {"effect": "colorsequence", "colors": ["#ff0000", "#00ff00", "#0000ff"],
               "params": {"speed": 30, "smooth": 40, "change_speed": 80},
               "flags": {}}
        res = fx.mgr.set_rgb("leak", "ring", rgb)
        self.assertTrue(res["ok"], res)
        off = A.RGB_OFF[("leak", "ring")]
        blk = bytes(fx.leak.report)[off:off + 67]
        self.assertEqual(struct.unpack_from(">H", blk, 23)[0], 1)
        self.assertEqual(struct.unpack_from(">H", blk, 25)[0], 3)
        dec = res["leak"]["rgb"]["ring"]
        self.assertEqual(dec["colors"], rgb["colors"])
        self.assertEqual(dec["params"], {"speed": 30, "smooth": 40, "change_speed": 80})

        # swiping +25 = change_speed, +27 = range (khong trung count)
        rgb = {"effect": "swiping", "colors": ["#ff0000", "#00ff00"],
               "params": {"speed": 35, "smooth": 10, "size": 5,
                          "change_speed": 90, "range": 25},
               "flags": {"reverse": True}}
        res = fx.mgr.set_rgb("leak", "ring", rgb)
        self.assertTrue(res["ok"], res)
        self.assertEqual(res["leak"]["rgb"]["ring"]["params"], rgb["params"])
        self.assertEqual(res["leak"]["rgb"]["ring"]["flags"], {"reverse": True})

    def test_invalid_rgb_rejected_no_write(self):
        fx = Fixture(self)
        before_d5 = bytes(fx.d5.report)
        before_leak = bytes(fx.leak.report)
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
                            "params": {"speed": float("nan")}, "flags": {}}),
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
        ]
        for dev, zone, rgb in cases:
            res = fx.mgr.set_rgb(dev, zone, rgb)
            self.assertFalse(res["ok"], (dev, zone, rgb))
            self.assertIsInstance(res["error"], str)
        self.assertEqual(bytes(fx.d5.report), before_d5)
        self.assertEqual(bytes(fx.leak.report), before_leak)
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])
        self.assertFalse(os.path.exists(fx.backup_d5))
        # encode_rgb_block cung tu choi
        with self.assertRaises(A.AquaError):
            A.encode_rgb_block(bytearray(67), "d5", {"effect": "bogus"})
        with self.assertRaises(A.AquaError):
            A.encode_rgb_block(bytearray(10), "d5", good_single)

    def test_colorswitch_only_d5_and_header_only_d5(self):
        fx = Fixture(self)
        res = fx.mgr.set_rgb("d5", "header", _rgb("rainbow"))
        self.assertTrue(res["ok"], res)
        res = fx.mgr.set_rgb("d5", "ring", _rgb("colorswitch",
                                                colors=["#00ff00", "#ff0000"]))
        self.assertTrue(res["ok"], res)
        self.assertEqual(res["d5"]["rgb"]["ring"]["effect"], "colorswitch")

    def test_light_validation(self):
        fx = Fixture(self)
        for patch in ({"brightness": -1}, {"brightness": 101}, {"brightness": float("nan")},
                      {"brightness": True}, {"brightness": "abc"}, {"on": 1},
                      {"on": "true"}, {}, None, "x"):
            res = fx.mgr.set_light("d5", patch)
            self.assertFalse(res["ok"], patch)
        res = fx.mgr.set_light("bogus", {"on": True})
        self.assertFalse(res["ok"])
        self.assertEqual(fx.d5.log, [])
        self.assertEqual(fx.leak.log, [])


class TestApiIntegration(unittest.TestCase):
    def _ctrl(self, mgr):
        ctrl = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
        ctrl._aqua_mgr_inst = mgr
        ctrl._lock = threading.RLock()
        ctrl._log = lambda _m: None
        ctrl._aqua_proc_lock = threading.Lock()
        ctrl._aqua_proc_ts = 0.0
        ctrl._aqua_proc_val = False
        ctrl._aqua_proc_busy = True       # khong do tien trinh trong test
        return ctrl

    def test_controller_and_js_api_methods(self):
        fx = Fixture(self)
        ctrl = self._ctrl(fx.mgr)
        api = astryx_api.AstryxJsApi(ctrl)
        for name in ("aqua_info", "aqua_set_channel", "aqua_set_light",
                     "aqua_set_rgb", "aqua_restore"):
            self.assertTrue(callable(getattr(ctrl, name)), name)
            self.assertTrue(callable(getattr(api, name)), name)

        info = api.aqua_info()
        self.assertTrue(info["ok"])
        self.assertIn("live", info)
        self.assertIn("d5", info)
        self.assertEqual(info["d5"]["pump"]["pct"], 70.0)
        self.assertEqual(len(info["effects"]), 14)
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])

        res = api.aqua_set_light("d5", {"brightness": 55})
        self.assertTrue(res["ok"])
        self.assertEqual(res["d5"]["light"]["brightness"], 55)
        res = api.aqua_set_channel("fan", {"mode": "manual", "pct": 45})
        self.assertTrue(res["ok"])
        self.assertEqual(res["d5"]["fan"]["pct"], 45.0)
        res = api.aqua_set_rgb("leak", "ring", _rgb("single", colors=["#123456"]))
        self.assertTrue(res["ok"])
        self.assertEqual(res["leak"]["rgb"]["ring"]["colors"], ["#123456"])
        res = api.aqua_restore("d5")
        self.assertTrue(res["ok"])
        self.assertEqual(fx.d5.report[237], 191)

        # JS API nhan refresh=True
        fx.mgr.info()
        fx.d5.log.clear()
        api.aqua_info(refresh=True)
        self.assertTrue(any(e[0] == "get" for e in fx.d5.log))

    def test_api_never_raises(self):
        class Boom:
            def info(self, *a, **k):
                raise RuntimeError("noi bo hong")

            def set_channel(self, *a, **k):
                raise ValueError("bad")

            def set_light(self, *a, **k):
                raise ValueError("bad")

            def set_rgb(self, *a, **k):
                raise ValueError("bad")

            def restore(self, *a, **k):
                raise ValueError("bad")

        ctrl = self._ctrl(Boom())
        api = astryx_api.AstryxJsApi(ctrl)
        calls = (
            (lambda: api.aqua_info(), "noi bo hong"),
            (lambda: api.aqua_set_channel("pump", {"mode": "manual", "pct": 50}), "bad"),
            (lambda: api.aqua_set_light("d5", {"on": True}), "bad"),
            (lambda: api.aqua_set_rgb("d5", "ring", _rgb("single")), "bad"),
            (lambda: api.aqua_restore("d5"), "bad"),
        )
        for call, expected in calls:
            res = call()
            self.assertIsInstance(res, dict)
            self.assertFalse(res["ok"])
            self.assertIn(expected, res["error"])

    def test_aqua_telemetry_shape(self):
        fx = Fixture(self)
        ctrl = self._ctrl(fx.mgr)

        class Reader:
            def __init__(self, snap):
                self._snap = snap

            def snapshot(self):
                return copy.deepcopy(self._snap)

        d5_snap = aqua_d5next.empty_snapshot(True)
        d5_snap["coolant"] = 31.25
        leak_snap = aqua_leakshield.empty_snapshot(True)
        leak_snap["pressure_mbar"] = 1000.0
        with mock.patch.object(aqua_d5next, "shared", return_value=Reader(d5_snap)), \
                mock.patch.object(aqua_leakshield, "shared", return_value=Reader(leak_snap)):
            tel = astryx_api.AstryxController._aqua_tel(ctrl)
        self.assertEqual(set(tel), {"d5", "leak", "aquasuite"})
        self.assertEqual(tel["d5"]["coolant"], 31.25)
        self.assertEqual(tel["leak"]["pressure_mbar"], 1000.0)
        self.assertIs(tel["aquasuite"], False)

        # get_telemetry phai co khoa "aqua" (nhe, khong doc feature report)
        src = inspect.getsource(astryx_api.AstryxController.get_telemetry)
        self.assertIn('"aqua": self._aqua_tel()', src)
        self.assertEqual(fx.d5.writes(), [])
        self.assertEqual(fx.leak.writes(), [])


# ------------------------------------------------------ aqua_stop_suite gia --
class _FakeAquaOps:
    """Ops gia lap cho aqua_stop_suite_run; khong cham tien trinh/dich vu that."""

    def __init__(self, procs=(), service="stopped", stop_after_queries=None,
                 close_works=False, kill_works=True, process_error=None):
        self.procs = {str(x).lower() for x in procs}
        self.service = service
        self.stop_after_queries = stop_after_queries
        self.close_works = close_works
        self.kill_works = kill_works
        self.calls = []
        self.sleeps = []
        self._stop_requested = False
        self._queries_after_stop = 0
        self._service_stopped = service == "stopped"
        self.close_error = None
        self.kill_error = None
        self.query_error = None
        self.stop_error = None
        self.process_error = process_error

    def process_running(self, name):
        self.calls.append(("process_running", name))
        if self.process_error:
            raise RuntimeError(self.process_error)
        return any(astryx_api._aqua_proc_name_matches(running, (name,))
                   for running in self.procs)

    def request_close(self, name):
        self.calls.append(("request_close", name))
        if self.close_error:
            raise RuntimeError(self.close_error)
        if self.close_works:
            self.procs.discard(str(name).lower())

    def kill_processes(self, name):
        self.calls.append(("kill_processes", name))
        if self.kill_error:
            raise RuntimeError(self.kill_error)
        lname = str(name).lower()
        if (lname == astryx_api.AQUA_SERVICE_HELPER_PROC
                and self.service not in ("missing", "stopped")
                and not self._service_stopped):
            raise AssertionError("helper killed before service stopped")
        if self.kill_works:
            self.procs.discard(lname)

    def query_service(self, name):
        self.calls.append(("query_service", name))
        if self.query_error:
            raise RuntimeError(self.query_error)
        if self.service == "missing":
            return "missing"
        if self.service == "stopped" or self._service_stopped:
            return "stopped"
        if self._stop_requested:
            self._queries_after_stop += 1
            if (self.stop_after_queries is not None
                    and self._queries_after_stop >= self.stop_after_queries):
                self._service_stopped = True
                return "stopped"
        return "running"

    def stop_service(self, name):
        self.calls.append(("stop_service", name))
        if self.stop_error:
            raise RuntimeError(self.stop_error)
        self._stop_requested = True

    def sleep(self, seconds):
        self.sleeps.append(seconds)
        self.calls.append(("sleep", seconds))


class TestAquaStopSuite(unittest.TestCase):
    def _ctrl(self):
        ctrl = astryx_api.AstryxController.__new__(astryx_api.AstryxController)
        logs = []
        ctrl._log = logs.append
        ctrl._aqua_proc_lock = threading.Lock()
        ctrl._aqua_proc_ts = 0.0
        ctrl._aqua_proc_val = True
        ctrl._aqua_proc_busy = True
        return ctrl, logs

    @staticmethod
    def _idx(ops, op, arg=None):
        for i, call in enumerate(ops.calls):
            if call[0] == op and (arg is None or (len(call) > 1 and call[1] == arg)):
                return i
        raise AssertionError(f"khong thay {op} {arg}")

    def test_full_order_close_wait_kill_then_service_then_helper(self):
        ops = _FakeAquaOps(
            procs={"aquasuite.exe", "aquacomputerservice.exe",
                   "aquacomputerservicehelper.exe"},
            service="running", stop_after_queries=3,
            close_works=False, kill_works=True)
        res = astryx_api.aqua_stop_suite_run(ops)
        self.assertEqual(res, {"ok": True, "running": False})

        idx_close = self._idx(ops, "request_close", "aquasuite.exe")
        idx_kill_aqua = self._idx(ops, "kill_processes", "aquasuite.exe")
        idx_stop_svc = self._idx(ops, "stop_service", "Aqua Computer Service")
        idx_kill_helper = self._idx(
            ops, "kill_processes", "aquacomputerservicehelper.exe")
        self.assertLess(idx_close, idx_kill_aqua)
        self.assertLess(idx_kill_aqua, idx_stop_svc)
        self.assertLess(idx_stop_svc, idx_kill_helper)

        # Khong bao gio kill tien trinh dich vu.
        self.assertNotIn(("kill_processes", "aquacomputerservice.exe"), ops.calls)

        # Da gui WM_CLOSE, cho process con song du ~5s roi moi kill.
        close_wait = sum(dt for kind, dt in ops.calls[idx_close:idx_kill_aqua]
                         if kind == "sleep")
        self.assertAlmostEqual(close_wait, 5.0, places=6)

        # stop_service -> poll toi STOPPED roi moi helper.
        queries = [c for c in ops.calls[idx_stop_svc:idx_kill_helper]
                   if c[0] == "query_service"]
        self.assertEqual(len(queries), 3)
        svc_wait = sum(dt for kind, dt in ops.calls[idx_stop_svc:idx_kill_helper]
                       if kind == "sleep")
        self.assertAlmostEqual(svc_wait, 0.2, places=6)
        self.assertAlmostEqual(sum(ops.sleeps), 5.2, places=6)

    def test_service_missing_or_stopped_skips_stop_service(self):
        for service in ("missing", "stopped"):
            with self.subTest(service=service):
                ops = _FakeAquaOps(
                    procs={"aquasuite.exe", "aquacomputerservicehelper.exe"},
                    service=service, close_works=True, kill_works=True)
                res = astryx_api.aqua_stop_suite_run(ops)
                self.assertEqual(res, {"ok": True, "running": False})
                self.assertFalse(any(c[0] == "stop_service" for c in ops.calls))
                self.assertFalse(any(c[0] == "kill_processes"
                                     and c[1] == "aquacomputerservice.exe"
                                     for c in ops.calls))

    def test_service_not_stopping_fails_after_15s(self):
        ops = _FakeAquaOps(
            procs={"aquacomputerservice.exe", "aquacomputerservicehelper.exe"},
            service="running", stop_after_queries=None,
            close_works=False, kill_works=True)
        res = astryx_api.aqua_stop_suite_run(ops)
        self.assertFalse(res["ok"])
        self.assertTrue(res["running"])
        self.assertIsInstance(res["error"], str)
        self.assertIn("Không dừng được dịch vụ", res["error"])
        self.assertIn("15", res["error"])
        self.assertTrue(any(c[0] == "stop_service"
                            and c[1] == "Aqua Computer Service" for c in ops.calls))
        self.assertAlmostEqual(sum(ops.sleeps), 15.0, places=6)
        self.assertNotIn(("kill_processes", "aquacomputerservice.exe"), ops.calls)
        self.assertFalse(any(c[0] == "kill_processes"
                             and c[1] == "aquacomputerservicehelper.exe"
                             for c in ops.calls))

    def test_controller_service_failure_returns_dict_and_cache(self):
        ops = _FakeAquaOps(
            procs={"aquacomputerservice.exe", "aquacomputerservicehelper.exe"},
            service="running", stop_after_queries=None)
        ctrl, logs = self._ctrl()
        ctrl._aqua_proc_val = True
        res = ctrl.aqua_stop_suite(ops=ops)
        self.assertEqual(set(res), {"ok", "error", "running"})
        self.assertIs(res["ok"], False)
        self.assertIs(res["running"], True)
        self.assertIsInstance(res["error"], str)
        self.assertTrue(any(ord(ch) > 127 for ch in res["error"]))
        self.assertTrue(ctrl._aqua_proc_val)
        self.assertGreater(ctrl._aqua_proc_ts, 0.0)
        self.assertFalse(ctrl._aqua_proc_busy)
        self.assertEqual(len(logs), 1)
        self.assertTrue(logs[0].startswith("Tắt aquasuite thất bại: "))

    def test_exact_names_ignore_lookalikes(self):
        wanted = ("aquasuite.exe", "aquacomputerservice.exe",
                  "aquacomputerservicehelper.exe")
        self.assertEqual(astryx_api.AQUA_PROC_NAMES, wanted)
        self.assertEqual(astryx_api.AstryxController.AQUA_PROC_NAMES, wanted)
        for name in ("AQUASUITE.EXE", "AquaComputerService.exe",
                     "AquaComputerServiceHelper.EXE"):
            self.assertTrue(astryx_api._aqua_proc_name_matches(name), name)
        for name in ("myaquasuite.exe", "aquasuite.exe.bak", "aquasuite.exe ",
                     "AquaComputerServiceHelperX.exe",
                     "aquacomputerservice.exe2", "xAquaComputerService.exe",
                     "Aqua Computer Service", ""):
            self.assertFalse(astryx_api._aqua_proc_name_matches(name), name)

        ops = _FakeAquaOps(
            procs={"myaquasuite.exe", "aquasuite.exe.bak",
                   "AquaComputerServiceHelperX.exe",
                   "AquaComputerServiceX.exe"},
            service="stopped")
        res = astryx_api.aqua_stop_suite_run(ops)
        self.assertEqual(res, {"ok": True, "running": False})
        self.assertFalse(any(c[0] in ("request_close", "kill_processes",
                                      "stop_service", "sleep")
                             for c in ops.calls))

    def test_controller_success_updates_cache_and_logs_once(self):
        ops = _FakeAquaOps(procs={"aquasuite.exe"}, service="stopped",
                           close_works=True)
        ctrl, logs = self._ctrl()
        old_ts = ctrl._aqua_proc_ts
        res = ctrl.aqua_stop_suite(ops=ops)
        self.assertEqual(res, {"ok": True, "running": False})
        self.assertFalse(ctrl._aqua_proc_val)
        self.assertNotEqual(ctrl._aqua_proc_ts, old_ts)
        self.assertGreater(ctrl._aqua_proc_ts, 0.0)
        self.assertFalse(ctrl._aqua_proc_busy)
        self.assertEqual(logs, ["Đã tắt aquasuite chạy ngầm."])

    def test_js_api_aqua_stop_suite_returns_dict(self):
        ops = _FakeAquaOps(procs={"aquasuite.exe",
                                  "aquacomputerservicehelper.exe"},
                           service="stopped", close_works=True)
        ctrl, logs = self._ctrl()
        api = astryx_api.AstryxJsApi(ctrl)
        params = list(inspect.signature(
            astryx_api.AstryxJsApi.aqua_stop_suite).parameters)
        self.assertEqual(params, ["self"])
        with mock.patch.object(astryx_api, "_WinAquaOps", lambda: ops):
            res = api.aqua_stop_suite()
        self.assertEqual(res, {"ok": True, "running": False})
        self.assertEqual(len(logs), 1)

    def test_controller_never_raises_when_ops_raises(self):
        ops = _FakeAquaOps(service="stopped", process_error="nội bộ hỏng")
        ctrl, logs = self._ctrl()
        res = ctrl.aqua_stop_suite(ops=ops)
        self.assertIsInstance(res, dict)
        self.assertIs(res["ok"], False)
        self.assertIs(res["running"], True)
        self.assertIn("Không tắt được aquasuite", res["error"])
        self.assertIn("nội bộ hỏng", res["error"])
        self.assertTrue(ctrl._aqua_proc_val)
        self.assertFalse(ctrl._aqua_proc_busy)
        self.assertEqual(len(logs), 1)
        self.assertTrue(logs[0].startswith("Tắt aquasuite thất bại: "))

        ctrl2, logs2 = self._ctrl()
        with mock.patch.object(astryx_api, "_WinAquaOps",
                               side_effect=RuntimeError("khong tao duoc")):
            res2 = ctrl2.aqua_stop_suite()
        self.assertIsInstance(res2, dict)
        self.assertIs(res2["ok"], False)
        self.assertIs(res2["running"], True)
        self.assertEqual(len(logs2), 1)


if __name__ == "__main__":
    unittest.main()
