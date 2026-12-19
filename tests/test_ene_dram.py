"""Test gia lap cho ene_dram (khong can Windows/pythonnet)."""

import copy
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import aura_mb
import ene_dram
from ene_dram import EneDram

REG_INDEX = 0x00
REG_DATA_RW = 0x01
REG_DATA_RD = 0x81


class FakeEne:
    """Thiet bi ENE gia: giu thanh ghi 16 bit, ghi lai moi lenh."""

    def __init__(self, name, leds=8, mode=5, speed=2, direct=0, direction=0,
                 colors=None, direct_colors=None):
        self.regs = {}
        raw = name.encode("ascii")
        for i, b in enumerate(raw[:16]):
            self.regs[0x1000 + i] = b
        for i in range(len(raw), 16):
            self.regs[0x1000 + i] = 0
        self.regs[0x1C02] = leds
        self.regs[0x8021] = mode
        self.regs[0x8022] = speed
        self.regs[0x8020] = direct
        self.regs[0x8023] = direction
        self.regs[0x80A0] = 1
        if colors is None:
            # 3 byte/LED, thu tu R,B,G
            colors = []
            for i in range(leds):
                colors += [255, 0, 0] if i % 2 == 0 else [0, 255, 0]
        for i, v in enumerate(colors):
            self.regs[0x8160 + i] = v
        if direct_colors is None:
            direct_colors = [0] * (3 * leds)
        for i, v in enumerate(direct_colors):
            self.regs[0x8100 + i] = v
        self.pointer = 0


class FakeBus:
    """SMBus gia theo dung API RAMSPDToolkit.I2CSMBus.SMBusInterface."""

    def __init__(self, port, devices):
        self.PortID = port
        self.devices = devices
        self.tx = []                 # (op, addr, ...)

    @staticmethod
    def _reg(pointer):
        return ((pointer & 0xFF) << 8) | ((pointer >> 8) & 0xFF)

    def i2c_smbus_read_byte(self, addr):
        self.tx.append(("read_byte", addr))
        return 0 if addr in self.devices else -19

    def i2c_smbus_write_word_data(self, addr, cmd, word):
        self.tx.append(("write_word", addr, cmd, word))
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != 0:
            return -22
        d.pointer = word
        return 0

    def i2c_smbus_read_byte_data(self, addr, cmd):
        self.tx.append(("read_byte_data", addr, cmd))
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != REG_DATA_RD:
            return -22
        return d.regs.get(self._reg(d.pointer), 0)

    def i2c_smbus_write_byte_data(self, addr, cmd, val):
        self.tx.append(("write_byte_data", addr, cmd, val))
        d = self.devices.get(addr)
        if d is None:
            return -19
        if cmd != REG_DATA_RW:
            return -22
        d.regs[self._reg(d.pointer)] = val
        return 0

    def i2c_smbus_write_block_data(self, addr, cmd, length, data):
        self.tx.append(("write_block", addr, cmd, length, bytes(data)))
        d = self.devices.get(addr)
        if d is None:
            return -19
        return 0


class EneTestBase(unittest.TestCase):
    def setUp(self):
        self.dev71 = FakeEne("AUDA0-E6K5-0101", leds=8, mode=5, speed=4,
                             colors=[255, 0, 0] * 8)
        self.dev73 = FakeEne("AUMA0-E6K5-0101", leds=4, mode=2, speed=1,
                             colors=[10, 20, 30] * 4)
        self.dev75 = FakeEne("XXXX-UNKNOWN-00", leds=8, mode=5, speed=2)
        self.spd51 = FakeEne("SPD-HUB-DDR5", leds=8, mode=5, speed=2)
        self.bus0 = FakeBus(0, {0x51: self.spd51, 0x71: self.dev71,
                                0x73: self.dev73, 0x75: self.dev75})
        self.bus1 = FakeBus(1, {})
        self.driver = EneDram(log=lambda m: None,
                              buses_getter=lambda: [self.bus0, self.bus1])

    def all_tx(self):
        return self.bus0.tx + self.bus1.tx

    def clear_tx(self):
        self.bus0.tx.clear()
        self.bus1.tx.clear()

    def assert_only_probe_range(self):
        for tx in self.all_tx():
            addr = tx[1]
            self.assertTrue(0x70 <= addr <= 0x77,
                            f"giao dịch tới địa chỉ ngoài 0x70-0x77: {tx}")

    def assert_no_0xAA(self):
        for tx in self.all_tx():
            if tx[0] == "write_byte_data":
                self.assertNotEqual(tx[3], 0xAA, f"ghi 0xAA: {tx}")
            if tx[0] == "write_block" and tx[1] == 0x80A0:
                self.assertNotIn(0xAA, tx[4])


class TestDetect(EneTestBase):
    def test_detect_only_verified_ene(self):
        sticks = self.driver.detect()
        self.assertEqual([(s["bus_port"], s["addr"]) for s in sticks],
                         [(0, 0x71), (0, 0x73)])
        self.assertEqual(sticks[0]["name"], "AUDA0-E6K5-0101")
        self.assertEqual(sticks[0]["leds"], 8)
        self.assertEqual(sticks[1]["name"], "AUMA0-E6K5-0101")
        self.assertEqual(sticks[1]["leds"], 4)
        # Khong co ghi gia tri nao khi chi doc/quet
        self.assert_only_probe_range()
        self.assertFalse([tx for tx in self.all_tx() if tx[0] == "write_byte_data"])
        self.assert_no_0xAA()
        # 0x51 (SPD) va 0x75 (ten la) khong duoc doc/ghi ngoai vung probe
        self.assertFalse([tx for tx in self.all_tx() if tx[1] == 0x51])

    def test_unknown_0x75_never_written(self):
        self.driver.detect()
        self.clear_tx()
        self.driver.apply("static", (255, 255, 255), speed=2, brightness=100)
        self.assertFalse([tx for tx in self.all_tx() if tx[1] == 0x75])
        self.assert_only_probe_range()


class TestApply(EneTestBase):
    def test_rgb_order_brightness_and_registers(self):
        self.driver.detect()
        self.clear_tx()
        self.driver.apply("static", (200, 100, 50), speed=3, brightness=50)
        self.assert_only_probe_range()
        self.assert_no_0xAA()
        # Khong cham vao thiet bi chua xac minh
        self.assertFalse([tx for tx in self.all_tx() if tx[1] == 0x75])
        addr_written = {tx[1] for tx in self.all_tx()
                        if tx[0] in ("write_word", "write_byte_data")}
        self.assertTrue(addr_written.issubset({0x71, 0x73}))
        # brightness 50: (200,100,50) -> (100,50,25); byte tren ENE la R,B,G
        for dev, leds in ((self.dev71, 8), (self.dev73, 4)):
            self.assertEqual(dev.regs[0x8021], 1)
            self.assertEqual(dev.regs[0x8022], 3)
            self.assertEqual(dev.regs[0x8020], 0)
            self.assertEqual(dev.regs[0x80A0], 1)
            for i in range(leds):
                base = 0x8160 + 3 * i
                self.assertEqual(dev.regs[base], 100)
                self.assertEqual(dev.regs[base + 1], 25)
                self.assertEqual(dev.regs[base + 2], 50)

    def test_register_number_byte_swapped(self):
        self.driver.detect()
        self.clear_tx()
        self.driver.apply("breathing", (10, 20, 30), speed=2, brightness=100)
        words = [tx[3] for tx in self.bus0.tx
                 if tx[0] == "write_word" and tx[1] in (0x71, 0x73)]
        # 0x8021 -> word 0x2180; 0x8022 -> 0x2280; 0x80A0 -> 0xA080;
        # 0x8160 -> 0x6081; 0x8020 -> 0x2080
        for want in (0x2180, 0x2280, 0xA080, 0x6081, 0x2080):
            self.assertIn(want, words)
        # Dao nguoc lai dung so thanh ghi goc
        for w in words:
            reg = ((w & 0xFF) << 8) | ((w >> 8) & 0xFF)
            self.assertTrue(0x8000 <= reg <= 0x8200 or reg == 0x80A0, hex(w))

    def test_off_sets_mode_zero(self):
        self.driver.detect()
        self.clear_tx()
        self.driver.off()
        self.assert_only_probe_range()
        self.assert_no_0xAA()
        for dev in (self.dev71, self.dev73):
            self.assertEqual(dev.regs[0x8021], 0)
            self.assertEqual(dev.regs[0x80A0], 1)
        self.assertFalse([tx for tx in self.all_tx() if tx[0] == "write_byte_data"
                          and tx[1] == 0x75])


class TestRestore(EneTestBase):
    def test_test_pattern_restores_old_state(self):
        self.driver.detect()
        old = {addr: copy.deepcopy(dev.regs)
               for addr, dev in ((0x71, self.dev71), (0x73, self.dev73))}
        slept = []

        def fake_sleep(sec):
            slept.append(sec)
            # Trong luc cho: LED phai la do tinh (mode 1), mau R=255 B=0 G=0
            for dev in (self.dev71, self.dev73):
                self.assertEqual(dev.regs[0x8021], 1)
                self.assertEqual(dev.regs[0x8160], 255)
                self.assertEqual(dev.regs[0x8161], 0)
                self.assertEqual(dev.regs[0x8162], 0)

        self.driver.test_pattern(seconds=3, sleep=fake_sleep)
        self.assertEqual(slept, [3])
        # Khoi phuc dung mode/speed/direct/colors cua tung thanh
        for addr, dev in ((0x71, self.dev71), (0x73, self.dev73)):
            for reg in list(old[addr].keys()):
                if 0x8020 <= reg <= 0x8023 or 0x80A0 == reg or \
                        0x8160 <= reg < 0x8160 + 3 * 16:
                    self.assertEqual(dev.regs.get(reg), old[addr][reg],
                                     f"0x{addr:02X} reg 0x{reg:04X}")
        self.assert_only_probe_range()
        self.assert_no_0xAA()


class TestConfig(unittest.TestCase):
    def test_fill_cfg_defaults_and_clamp(self):
        cfg = {}
        rl = ene_dram.fill_cfg(cfg)
        self.assertEqual(rl["enabled"], True)
        self.assertEqual(rl["sync_mb"], True)
        self.assertEqual(rl["effect"], "static")
        self.assertRegex(rl["color"], r"^#[0-9a-f]{6}$")
        self.assertEqual(rl["brightness"], 100)
        self.assertEqual(rl["speed"], 2)
        cfg2 = {"ram_led": {"enabled": False, "sync_mb": False, "effect": "bogus",
                            "color": "zzz", "brightness": 999, "speed": -3}}
        rl2 = ene_dram.fill_cfg(cfg2)
        self.assertFalse(rl2["enabled"])
        self.assertFalse(rl2["sync_mb"])
        self.assertEqual(rl2["effect"], "static")
        self.assertEqual(rl2["color"], "#ff0050")
        self.assertEqual(rl2["brightness"], 100)
        self.assertEqual(rl2["speed"], 0)

    def test_sync_mb_mapping(self):
        mb = aura_mb.default_cfg()
        mb["sync"] = True
        mb["all"].update(mode="Breathing", color="#00ff00", brightness=40)
        cfg = {"ram_led": {"sync_mb": True, "speed": 1}, "mb_led": mb}
        res = ene_dram.resolve(cfg)
        self.assertEqual(res["effect"], "breathing")
        self.assertEqual(res["color"], (0, 255, 0))
        self.assertEqual(res["brightness"], 40)
        self.assertEqual(res["speed"], 1)

        mb["all"].update(mode=aura_mb.TEMP_MODE, color="#123456", brightness=80)
        mb["temp"] = {"colors": ["#112233", "#445566", "#778899"]}
        res = ene_dram.resolve({"ram_led": {"sync_mb": True}, "mb_led": mb})
        self.assertEqual(res["effect"], "static")
        self.assertEqual(res["color"], (0x11, 0x22, 0x33))
        self.assertEqual(res["brightness"], 80)
        res = ene_dram.resolve({"ram_led": {"sync_mb": True}, "mb_led": mb},
                               temp_color="#abcdef")
        self.assertEqual(res["effect"], "static")
        self.assertEqual(res["color"], (0xab, 0xcd, 0xef))

        mb["sync"] = False
        for p in mb["ports"].values():
            p["off"] = True
        res = ene_dram.resolve({"ram_led": {"sync_mb": True}, "mb_led": mb})
        self.assertEqual(res["effect"], "off")

    def test_no_sync_uses_own_cfg(self):
        mb = aura_mb.default_cfg()
        mb["all"].update(mode="Rainbow", color="#ff0000", brightness=10)
        cfg = {"ram_led": {"sync_mb": False, "effect": "spectrum", "color": "#00ff00",
                           "brightness": 60, "speed": 4}, "mb_led": mb}
        res = ene_dram.resolve(cfg)
        self.assertEqual(res["effect"], "spectrum")
        self.assertEqual(res["color"], (0, 255, 0))
        self.assertEqual(res["brightness"], 60)
        self.assertEqual(res["speed"], 4)


if __name__ == "__main__":
    unittest.main()
