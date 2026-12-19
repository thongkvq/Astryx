"""Test tinh (khong phan cung) cho GLACIS LED v2: nguon nhiet, canh bao nuoc, Lang kinh, RAM theo main, preset."""

from __future__ import annotations

import os
import sys
import threading
import time
import types
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import aura_mb
import ene_dram
import glacis_api
from glacis_api import GlacisController


class FakeAura:
    def __init__(self):
        self.opened = False
        self.pause_temp = False
        self.effects = []
        self.directs = []
        self.lock = threading.RLock()
        self.ev = threading.Event()

    @property
    def is_open(self):
        return self.opened

    def open(self):
        self.opened = True

    def close(self):
        self.opened = False

    def effect_channel(self, ch):
        return ch + 1

    def set_effect(self, ch, mode, rgb=(0, 0, 0)):
        with self.lock:
            self.effects.append((ch, mode))

    def direct(self, ch, colors):
        with self.lock:
            self.directs.append((ch, [tuple(c) for c in colors]))
        self.ev.set()


class FakeClock:
    def __init__(self, t=0.0):
        self.t = float(t)
        self.lock = threading.Lock()

    def __call__(self):
        with self.lock:
            return self.t


def wait_until(fn, timeout=2.0):
    end = time.time() + timeout
    while time.time() < end:
        if fn():
            return True
        time.sleep(0.01)
    return bool(fn())


def mb_cfg(source="cpu", mode=None, t_low=45.0, t_high=80.0, colors=None,
           alarm_flash=True, brightness=100):
    m = aura_mb.default_cfg()
    m["sync"] = True
    m["all"].update(mode=mode or aura_mb.TEMP_MODE, brightness=brightness)
    m["temp"].update(source=source, alarm_flash=alarm_flash, t_low=t_low,
                     t_high=t_high, colors=colors or ["#00a0ff", "#00ff60", "#ff0030"])
    return aura_mb.fill_cfg({"mb_led": m})


def water_colors():
    return aura_mb.led_temp_defaults("water")["colors"]


class TestDefaults(unittest.TestCase):
    def test_led_temp_defaults(self):
        cpu = aura_mb.led_temp_defaults("cpu")
        self.assertEqual((cpu["t_low"], cpu["t_high"]), (45.0, 80.0))
        self.assertEqual(cpu["colors"], ["#00a0ff", "#00ff60", "#ff0030"])
        gpu = aura_mb.led_temp_defaults("gpu")
        self.assertEqual((gpu["t_low"], gpu["t_high"]), (40.0, 80.0))
        self.assertEqual(gpu["colors"], cpu["colors"])
        mx = aura_mb.led_temp_defaults("max")
        self.assertEqual((mx["t_low"], mx["t_high"]), (45.0, 85.0))
        wat = aura_mb.led_temp_defaults("water")
        self.assertEqual((wat["t_low"], wat["t_high"]), (28.0, 40.0))
        self.assertEqual(wat["colors"], ["#3fb6e8", "#ff9a1f", "#ff0a2b"])
        self.assertEqual(aura_mb.led_temp_defaults(None), cpu)

    def test_old_config_without_source_defaults_cpu(self):
        m = aura_mb.fill_cfg({"mb_led": {"temp": {"t_low": 50, "t_high": 70,
                                                  "colors": ["#112233", "#445566", "#778899"]}}})
        self.assertEqual(m["temp"]["source"], "cpu")
        self.assertIs(m["temp"]["alarm_flash"], True)
        self.assertEqual(m["temp"]["t_low"], 50)
        be = aura_mb.effective(m, "g1")
        self.assertNotEqual(be["mode"], aura_mb.PRISM_MODE)
        bad = aura_mb.fill_cfg({"mb_led": {"temp": {"source": "bogus", "alarm_flash": False}}})
        self.assertEqual(bad["temp"]["source"], "cpu")
        self.assertIs(bad["temp"]["alarm_flash"], False)

    def test_presets_meta(self):
        res = aura_mb.led_presets()
        self.assertTrue(res["ok"])
        ids = [p["id"] for p in res["presets"]]
        self.assertEqual(ids, ["rog_strix", "rog_strix_static", "rog_glacial",
                               "rog_glacial_breath", "rog_astral", "water_temp"])
        astral = res["presets"][4]
        self.assertEqual(astral["swatch"], list(aura_mb.PRISM_COLORS))
        self.assertIn(aura_mb.PRISM_MODE, [n for n, _, _ in aura_mb.EFFECTS])
        self.assertIs(aura_mb.EFFECT_COLOR[aura_mb.PRISM_MODE], False)

    def test_water_freshness(self):
        now = 1000.0
        self.assertIsNone(aura_mb.fresh_water_temp([], now=now))
        self.assertIsNone(aura_mb.fresh_water_temp([[now - 10.1, 31.0]], now=now))
        self.assertEqual(aura_mb.fresh_water_temp([[now - 9.0, 31.0]], now=now), 31.0)


class TestSourceRead(unittest.TestCase):
    def _dummy(self, water=31.0, gpu=55.0):
        class Dummy:
            _gpu_sample = {"temp": gpu}
            _lock = threading.RLock()

            def _read_cpu_temp(self):
                return 61.0

            def _led_water_temp(self):
                return water

        return Dummy()

    def test_dispatch_per_source(self):
        d = self._dummy()
        self.assertEqual(GlacisController._read_led_temp(d, "cpu"), 61.0)
        self.assertEqual(GlacisController._read_led_temp(d, "gpu"), 55.0)
        self.assertEqual(GlacisController._read_led_temp(d, "water"), 31.0)
        self.assertEqual(GlacisController._read_led_temp(d, "max"), 61.0)
        d2 = self._dummy(water=None, gpu=72.0)
        self.assertIsNone(GlacisController._read_led_temp(d2, "water"))
        self.assertEqual(GlacisController._read_led_temp(d2, "max"), 72.0)

    def test_controller_water_stale(self):
        class Dummy:
            _water_lock = threading.RLock()
            _water_hist = [[time.time() - 11.0, 31.0]]

            def _led_water_temp(self):
                return GlacisController._led_water_temp(self)

        d = Dummy()
        self.assertIsNone(d._led_water_temp())
        d._water_hist = [[time.time() - 2.0, 33.0]]
        self.assertEqual(d._led_water_temp(), 33.0)

    def test_runner_passes_source_to_read_temp(self):
        seen = []
        aura = FakeAura()
        cfg = mb_cfg(source="gpu")
        runner = aura_mb.MbTempRunner(
            aura, lambda: cfg,
            lambda src: (seen.append(src), 55.0)[1],
            log=lambda _m: None)
        try:
            runner.start()
            self.assertTrue(wait_until(lambda: bool(aura.directs), 2.0))
            self.assertTrue(seen)
            self.assertTrue(all(s == "gpu" for s in seen))
        finally:
            runner.stop()


class TestGradientAndWater(unittest.TestCase):
    def test_water_gradient_28_34_40(self):
        cols = water_colors()
        d = aura_mb.led_temp_defaults("water")
        lo, hi = d["t_low"], d["t_high"]
        self.assertEqual(aura_mb.gradient(28, lo, hi, cols), (63, 182, 232))
        self.assertEqual(aura_mb.gradient(34, lo, hi, cols), (255, 154, 31))
        self.assertEqual(aura_mb.gradient(40, lo, hi, cols), (255, 10, 43))

    def test_runner_water_color_direct(self):
        aura = FakeAura()
        cfg = mb_cfg(source="water", t_low=28.0, t_high=40.0, colors=water_colors())
        runner = aura_mb.MbTempRunner(
            aura, lambda: cfg, lambda src: 34.0 if src == "water" else None,
            log=lambda _m: None)
        try:
            runner.start()
            self.assertTrue(wait_until(lambda: bool(aura.directs), 2.0))
            with aura.lock:
                colors = aura.directs[-1][1]
            base = aura_mb.gradient(34.0, 28.0, 40.0, water_colors())
            base = tuple(min(255, (v // 6) * 6) for v in base)
            self.assertEqual(colors[0], base)
            self.assertEqual(len(colors), 60)
        finally:
            runner.stop()

    def test_runner_missing_temp_keeps_last_color(self):
        aura = FakeAura()
        cfg = mb_cfg(source="water", t_low=28.0, t_high=40.0, colors=water_colors())
        temp = [34.0]
        runner = aura_mb.MbTempRunner(
            aura, lambda: cfg, lambda _src: temp[0], log=lambda _m: None)
        try:
            runner.start()
            self.assertTrue(wait_until(lambda: bool(aura.directs), 2.0))
            with aura.lock:
                n0 = len(aura.directs)
                last = aura.directs[-1][1]
            temp[0] = None
            time.sleep(0.5)
            with aura.lock:
                self.assertEqual(len(aura.directs), n0)
                self.assertEqual(aura.directs[-1][1], last)
        finally:
            runner.stop()


class TestPrism(unittest.TestCase):
    def test_prism_color_cycle(self):
        c0 = aura_mb.prism_color(0.0)
        self.assertEqual(c0, (255, 10, 43))
        self.assertEqual(aura_mb.prism_color(1.0 / 3.0), (138, 43, 226))
        self.assertEqual(aura_mb.prism_color(2.0 / 3.0), (0, 180, 255))
        self.assertNotEqual(c0, aura_mb.prism_color(0.5))
        self.assertEqual(c0, aura_mb.prism_color(1.0))
        self.assertEqual(aura_mb.prism_color(0.25), aura_mb.prism_color(1.25))

    def test_prism_frame_across_strip(self):
        frame = aura_mb.prism_frame(0.0, 60, brightness=100)
        self.assertEqual(len(frame), 60)
        self.assertNotEqual(frame[0], frame[30])
        self.assertEqual(frame[0], aura_mb.prism_color(0.0))

    def test_runner_prism_t0_t2_same_period(self):
        clock = FakeClock(0.0)
        aura = FakeAura()
        cfg = mb_cfg(mode=aura_mb.PRISM_MODE)
        runner = aura_mb.MbTempRunner(aura, lambda: cfg, lambda _s: None,
                                      log=lambda _m: None, clock=clock)
        try:
            runner.start()
            self.assertTrue(wait_until(lambda: bool(aura.directs), 2.0))
            with aura.lock:
                f0 = aura.directs[-1][1]
            self.assertEqual(len(f0), 60)
            self.assertEqual(f0[0], (255, 10, 43))
            with clock.lock:
                clock.t = 2.0
            self.assertTrue(wait_until(
                lambda: any(d[1] != f0 for d in aura.directs), 2.0))
            with aura.lock:
                f2 = aura.directs[-1][1]
            self.assertNotEqual(f2[0], f0[0])
            self.assertEqual(f2[0], aura_mb.prism_color(0.5))
            with clock.lock:
                clock.t = 4.0
            self.assertTrue(wait_until(
                lambda: any(d[1] == f0 for d in aura.directs), 2.0))
        finally:
            runner.stop()


class TestAlarmFlash(unittest.TestCase):
    def test_flash_red_off_and_return_gradient(self):
        alarm = [True]
        samples = []
        aura = FakeAura()
        cfg = mb_cfg(source="water", t_low=28.0, t_high=40.0, colors=water_colors())

        def on_sample(t, ema, rgb, source=None, alarm=False):
            samples.append((t, ema, rgb, source, alarm))

        runner = aura_mb.MbTempRunner(
            aura, lambda: cfg, lambda _s: 34.0, log=lambda _m: None,
            on_sample=on_sample, water_alarm=lambda: alarm[0])
        try:
            runner.start()
            self.assertTrue(wait_until(
                lambda: len({c[0] for _, colors in aura.directs
                             for c in colors[:1]}) >= 2, 2.0))
            with aura.lock:
                firsts = {d[1][0] for d in aura.directs}
            self.assertIn((255, 0, 0), firsts)
            self.assertIn((0, 0, 0), firsts)
            self.assertTrue(any(s[3] == "water" and s[4] is True for s in samples))
            alarm[0] = False
            base = aura_mb.gradient(34.0, 28.0, 40.0, water_colors())
            base = tuple(min(255, (v // 6) * 6) for v in base)
            self.assertTrue(wait_until(
                lambda: any(d[1][0] == base for d in aura.directs), 2.0))
            self.assertTrue(any(s[4] is False for s in samples))
        finally:
            runner.stop()

    def test_alarm_flash_off_keeps_gradient(self):
        aura = FakeAura()
        cfg = mb_cfg(source="water", t_low=28.0, t_high=40.0,
                     colors=water_colors(), alarm_flash=False)
        runner = aura_mb.MbTempRunner(
            aura, lambda: cfg, lambda _s: 34.0, log=lambda _m: None,
            water_alarm=lambda: True)
        try:
            runner.start()
            self.assertTrue(wait_until(lambda: bool(aura.directs), 2.0))
            base = aura_mb.gradient(34.0, 28.0, 40.0, water_colors())
            base = tuple(min(255, (v // 6) * 6) for v in base)
            with aura.lock:
                firsts = {d[1][0] for d in aura.directs}
            self.assertEqual(firsts, {base})
        finally:
            runner.stop()


class TestApplyCfg(unittest.TestCase):
    def test_apply_cfg_prism_prepares_like_temp(self):
        class FakeAuraApply:
            def __init__(self):
                self.writes = []
                self.effect_base = None
                self.fw = "AULA3-AR36-0106"

            def open(self):
                pass

            def sync_cfg(self, m):
                pass

            def effect_channel(self, ch):
                return aura_mb.effect_of(ch, self.fw, 1)

            def effect_channels(self, eff):
                return (0, 1, 2) if eff == 2 else (eff,)

            def color_slot(self, ch):
                return ch

            def _write(self, body):
                self.writes.append(list(body))

            _colors = aura_mb.AuraMainboard._colors

            def commit(self):
                self.writes.append([0x3F, 0x55])

        a = FakeAuraApply()
        m = mb_cfg(mode=aura_mb.PRISM_MODE)
        out = aura_mb.AuraMainboard.apply_cfg(a, m)
        self.assertTrue(any("=Lăng kính (Astral)" in x for x in out))
        codes = [w[4] for w in a.writes if w and w[0] == 0x35]
        self.assertTrue(codes)
        self.assertTrue(all(c == 0x01 for c in codes))
        rgb = tuple(int(aura_mb.PRISM_COLORS[0][i:i + 2], 16) for i in (1, 3, 5))
        body = [w for w in a.writes if w and w[0] == 0x36]
        self.assertTrue(body)
        self.assertEqual(tuple(body[0][4:7]), rgb)


class TestRamFollower(unittest.TestCase):
    def test_only_on_change_and_rate_limit(self):
        calls = []
        lock = threading.Lock()

        def write(rgb):
            with lock:
                calls.append((rgb, time.monotonic()))

        f = glacis_api.RamLedFollower(write, log=lambda _m: None)
        try:
            f.submit((255, 0, 0))
            self.assertTrue(wait_until(lambda: len(calls) >= 1, 1.0))
            self.assertEqual(calls[0][0], (252, 0, 0))
            f.submit((255, 0, 0))
            f.submit((254, 1, 2))
            time.sleep(0.3)
            self.assertEqual(len(calls), 1)
            t_end = time.monotonic() + 1.2
            i = 0
            while time.monotonic() < t_end:
                i += 1
                f.submit(((i * 37) % 256, (i * 91) % 256, (i * 53) % 256))
                time.sleep(0.05)
            time.sleep(0.25)
            with lock:
                snaps = list(calls)
            times = [t for _, t in snaps]
            self.assertLessEqual(len(times), 4)
            self.assertGreaterEqual(len(times), 2)
            for a, b in zip(times, times[1:]):
                self.assertGreaterEqual(b - a, 0.45)
            for a, b in zip(snaps, snaps[1:]):
                self.assertNotEqual(a[0], b[0])
        finally:
            f.stop()

    def test_error_logged_once_and_worker_keeps_alive(self):
        logs = []
        attempts = [0]

        def write(rgb):
            attempts[0] += 1
            if attempts[0] <= 2:
                raise RuntimeError("SMBus fail")

        f = glacis_api.RamLedFollower(write, log=logs.append)
        try:
            f.submit((255, 0, 0))
            self.assertTrue(wait_until(lambda: attempts[0] >= 1, 1.0))
            time.sleep(0.7)
            f.submit((0, 255, 0))
            self.assertTrue(wait_until(lambda: attempts[0] >= 2, 2.0))
            self.assertEqual(len([m for m in logs if "LED RAM" in m]), 1)
            f.submit((0, 0, 255))
            self.assertTrue(wait_until(lambda: attempts[0] >= 3, 2.0))
            self.assertEqual(len([m for m in logs if "LED RAM" in m]), 1)
        finally:
            f.stop()

    def test_controller_follows_alarm_red_and_sync(self):
        class Dummy:
            def __init__(self):
                self._lock = threading.RLock()
                self._mb_temp_sample = None
                self.submits = []
                self.ram_follower = types.SimpleNamespace(submit=self.submits.append)

            def _ram_led_follow(self, rgb, alarm=False, source=None):
                return GlacisController._ram_led_follow(self, rgb, alarm=alarm, source=source)

            def _on_mb_temp_sample(self, t, ema, rgb, source=None, alarm=False):
                return GlacisController._on_mb_temp_sample(self, t, ema, rgb,
                                                           source=source, alarm=alarm)

        d = Dummy()
        d.applied = {"mb_led": mb_cfg(source="water"),
                     "ram_led": {"enabled": True, "sync_mb": True}}
        d._on_mb_temp_sample(34.0, 34.0, (252, 150, 30), "water", True)
        self.assertEqual(d.submits[-1], (255, 0, 0))
        self.assertEqual(d._mb_temp_sample["source"], "water")
        self.assertIs(d._mb_temp_sample["alarm"], True)
        d._on_mb_temp_sample(34.0, 34.0, (252, 150, 30), "water", False)
        self.assertEqual(d.submits[-1], (252, 150, 30))
        self.assertIs(d._mb_temp_sample["alarm"], False)
        d._mb_temp_sample = None
        d.applied["ram_led"]["sync_mb"] = False
        n = len(d.submits)
        d._ram_led_follow((10, 20, 30), alarm=True, source="water")
        self.assertEqual(len(d.submits), n)


class TestPresetsApply(unittest.TestCase):
    class Dummy:
        def __init__(self):
            self._lock = threading.RLock()
            self.cfg = {"mb_led": aura_mb.default_cfg()}
            aura_mb.fill_cfg(self.cfg)
            ene_dram.fill_cfg(self.cfg)
            for i, p in enumerate(self.cfg["mb_led"]["ports"].values()):
                p["label"] = f"Nhãn {i}"
                p["plug"] = "argb" if i == 1 else "none"
                p["ch"] = 4 - i
            self.saved = 0

        def _save_cfg(self):
            self.saved += 1

    def test_preset_edits_draft_only_and_keeps_ports(self):
        d = self.Dummy()
        before = {pid: {k: p[k] for k in ("label", "plug", "ch")}
                  for pid, p in d.cfg["mb_led"]["ports"].items()}
        res = GlacisController.led_apply_preset(d, "rog_strix")
        self.assertTrue(res["ok"])
        m = d.cfg["mb_led"]
        self.assertIs(m["sync"], True)
        self.assertEqual(m["all"]["mode"], "Breathing")
        self.assertEqual(m["all"]["color"].lower(), "#ff0a2b")
        rl = d.cfg["ram_led"]
        self.assertIs(rl["sync_mb"], True)
        self.assertIs(rl["enabled"], True)
        # Nhip RAM khop voi Aura main (do tren may that)
        self.assertEqual(rl["speed"], ene_dram.SYNC_TEMPO_SPEED)
        after = {pid: {k: p[k] for k in ("label", "plug", "ch")}
                 for pid, p in m["ports"].items()}
        self.assertEqual(before, after)
        self.assertEqual(res["mb_led"]["all"]["mode"], "Breathing")
        self.assertIs(res["ram_led"]["sync_mb"], True)

    def test_water_preset_sets_source_and_defaults(self):
        d = self.Dummy()
        res = GlacisController.led_apply_preset(d, "water_temp")
        self.assertTrue(res["ok"])
        m = d.cfg["mb_led"]
        self.assertEqual(m["all"]["mode"], aura_mb.TEMP_MODE)
        self.assertEqual(m["temp"]["source"], "water")
        self.assertEqual(m["temp"]["t_low"], 28.0)
        self.assertEqual(m["temp"]["t_high"], 40.0)
        self.assertEqual(m["temp"]["colors"], water_colors())

    def test_astral_preset_and_invalid(self):
        d = self.Dummy()
        res = GlacisController.led_apply_preset(d, "rog_astral")
        self.assertTrue(res["ok"])
        self.assertEqual(d.cfg["mb_led"]["all"]["mode"], aura_mb.PRISM_MODE)
        bad = GlacisController.led_apply_preset(d, "khong_co")
        self.assertFalse(bad["ok"])

    def test_led_presets_controller(self):
        d = self.Dummy()
        res = GlacisController.led_presets(d)
        self.assertTrue(res["ok"])
        self.assertEqual(len(res["presets"]), 6)
        self.assertEqual(GlacisController.led_temp_defaults(d, "water")["t_low"], 28.0)


if __name__ == "__main__":
    unittest.main()
