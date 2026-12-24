"""Test tinh (khong phan cung) cho LED main Aura: runner, khoa thao tac, nhom kenh, Dynamic Lighting."""

from __future__ import annotations

import copy
import os
import sys
import threading
import time
import types
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import astryx_api
import aura_mb
from astryx_api import AstryxController


def make_table(n_argb=5, mb_leds=1):
    t = bytearray(60)
    t[0x02] = n_argb
    t[0x1B] = mb_leds
    return bytes(t)


class FakeDev:
    def __init__(self, fake):
        self.fake = fake
        self.opened = False
        self.queue = []

    def open_path(self, path):
        f = self.fake
        with f.lock:
            if f.fail_open:
                raise OSError("không mở được HID")
            self.opened = True
            self.queue = []
            f.opens += 1
            f.open_marks.append(len(f.packets))

    def close(self):
        if self.opened:
            self.opened = False
            with self.fake.lock:
                self.fake.closes += 1

    def write(self, buf):
        buf = list(buf)
        f = self.fake
        if f.on_write is not None:
            f.on_write(buf, threading.get_ident())
        with f.lock:
            if not self.opened:
                f.closed_writes += 1
                raise OSError("thiết bị đã đóng")
            if f.raise_on_write:
                f.write_errors += 1
                raise OSError(str(f.raise_on_write))
            f.packets.append((buf, threading.get_ident()))
            cmd = buf[1]
            if cmd == 0x82:
                fw = f.fw.encode("ascii")[:16]
                self.queue.append([0xEC, 0x02] + list(fw) + [0] * (63 - len(fw)))
            elif cmd == 0xB0:
                self.queue.append([0xEC, 0x30, 0, 0] + list(f.table))
            return 65

    def read(self, size, timeout):
        with self.fake.lock:
            if self.queue:
                return self.queue.pop(0)
            return b""


class FakeHid:
    def __init__(self, table=None, fw="AULA3-AR36-0106"):
        self.fw = fw
        self.table = table or make_table()
        self.lock = threading.RLock()
        self.packets = []          # (buf 65 byte, thread id)
        self.opens = 0
        self.closes = 0
        self.open_marks = []
        self.closed_writes = 0
        self.write_errors = 0
        self.raise_on_write = False
        self.fail_open = False
        self.on_write = None

    def enumerate(self, vid, pid):
        return [{"path": b"fake-1bed", "product_id": 0x1BED, "usage_page": 0xFF72,
                 "usage": 0x00A1, "interface_number": 2, "product_string": "Fake Aura"}]

    def device(self):
        return FakeDev(self)

    def snapshot(self):
        with self.lock:
            return list(self.packets)


def wait_until(pred, timeout=3.0):
    end = time.time() + timeout
    while time.time() < end:
        if pred():
            return True
        time.sleep(0.005)
    return bool(pred())


def make_mb(temp=None, **ports):
    m = aura_mb.default_cfg()
    if temp:
        m["temp"].update(temp)
    for pid, pv in ports.items():
        m["ports"][pid].update(pv)
    return aura_mb.fill_cfg({"mb_led": m})


def all_sync(mode, color="#ff0050", brightness=100):
    m = make_mb()
    m["sync"] = True
    m["all"].update(mode=mode, color=color, brightness=brightness)
    return aura_mb.fill_cfg({"mb_led": m})


class FakeClock:
    def __init__(self, t=0.0):
        self.t = float(t)
        self.lock = threading.Lock()

    def __call__(self):
        with self.lock:
            return self.t

    def advance(self, dt):
        with self.lock:
            self.t += float(dt)


class Stepper:
    """Dieu khien tung vong cua MbTempRunner bang Condition (khong sleep de doan)."""

    def __init__(self):
        self.cv = threading.Condition()
        self.done = 0
        self.allowed = 0
        self.stop_evt = None

    def wait(self, seconds):
        with self.cv:
            self.done += 1
            self.cv.notify_all()
            self.cv.wait_for(lambda: self.done <= self.allowed or
                             (self.stop_evt is not None and self.stop_evt.is_set()),
                             timeout=10.0)

    def wait_done(self, n, timeout=5.0):
        with self.cv:
            return self.cv.wait_for(lambda: self.done >= n, timeout)

    def allow(self, n):
        with self.cv:
            self.allowed = n
            self.cv.notify_all()

    def stop_and_wake(self):
        if self.stop_evt is not None:
            self.stop_evt.set()
        with self.cv:
            self.allowed = 1 << 30
            self.cv.notify_all()


class Harness:
    def __init__(self, applied_mb=None, draft_mb=None, read_temp=None,
                 water_alarm=None, clock=None, wait=None, fake=None):
        c = AstryxController.__new__(AstryxController)
        c._lock = threading.RLock()
        c._led_op_lock = threading.RLock()
        c._identify_lock = threading.Lock()
        c._dl_warned = False
        c._quitting = False
        mb = applied_mb or make_mb()
        c.cfg = {"mb_led": copy.deepcopy(draft_mb if draft_mb is not None else mb),
                 "ram_led": {}}
        c.applied = {"mb_led": copy.deepcopy(mb), "ram_led": {}}
        aura_mb.fill_cfg(c.cfg)
        aura_mb.fill_cfg(c.applied)
        self.logs = []
        c._log = self.logs.append
        self.saved = 0
        self.ram_calls = []

        def save_cfg():
            self.saved += 1

        def apply_ram(applied=None):
            self.ram_calls.append(applied)
            return None

        c._save_cfg = save_cfg
        c._apply_ram_led_hw = apply_ram
        c.ram_led = types.SimpleNamespace(off=lambda: None)
        c.aura = aura_mb.AuraMainboard(log=c._log)
        c.mb_temp = aura_mb.MbTempRunner(
            c.aura, lambda: aura_mb.fill_cfg(c.applied),
            read_temp or (lambda src: None), log=c._log,
            water_alarm=water_alarm, clock=clock, wait=wait)
        self.ctrl = c


def pack_len(packets, cmd, start=0):
    return sum(1 for buf, _ in packets[start:] if buf[1] == cmd)


class TestAnimFrame(unittest.TestCase):
    def test_all_effects_frames_and_brightness(self):
        for name, _, _ in aura_mb.EFFECTS:
            frame = aura_mb.anim_frame(name, 0.3, 12, "#ff0000", 100)
            self.assertEqual(len(frame), 12)
            for c in frame:
                self.assertEqual(len(c), 3)
                self.assertTrue(all(0 <= v <= 255 for v in c), name)
            self.assertEqual(aura_mb.anim_frame(name, 0.3, 12, "#ff0000", 0),
                             [(0, 0, 0)] * 12)
            half = aura_mb.anim_frame(name, 0.3, 12, "#ff0000", 50)
            self.assertTrue(all(max(c) <= 128 for c in half), name)

    def test_single_color_uses_user_color(self):
        for name, _, has_color in aura_mb.EFFECTS:
            if not has_color or name == aura_mb.PRISM_MODE:
                continue
            any_on = False
            for t in (0.0, 0.2, 0.6, 1.0, 1.5, 2.0):
                for c in aura_mb.anim_frame(name, t, 12, "#ff0000", 100):
                    if c != (0, 0, 0):
                        any_on = True
                        self.assertEqual((c[1], c[2]), (0, 0), name)
            self.assertTrue(any_on, name)

    def test_multi_color_ignores_user_color_and_varies(self):
        for name in ("Color Cycle", "Rainbow", "Wave"):
            a = aura_mb.anim_frame(name, 0.3, 12, "#ff0000", 100)
            b = aura_mb.anim_frame(name, 0.3, 12, "#0000ff", 100)
            self.assertEqual(a, b, name)
            self.assertNotEqual(aura_mb.anim_frame(name, 0.0, 12, brightness=100),
                                aura_mb.anim_frame(name, 1.0, 12, brightness=100), name)
        self.assertEqual(
            aura_mb.anim_frame(aura_mb.PRISM_MODE, 0.3, 12, "#ff0000", 100),
            aura_mb.anim_frame(aura_mb.PRISM_MODE, 0.3, 12, "#0000ff", 100))

    def test_dynamic_modes_change_over_time(self):
        off_t = {"Flash": 0.5, "Nhấp nháy": 0.2}
        for name in ("Breathing", "Flash", "Color Cycle", "Rainbow", "Wave",
                     "Chase", "Chase Fade", "Nhấp nháy"):
            self.assertTrue(aura_mb.is_dynamic_mode(name), name)
            self.assertNotEqual(
                aura_mb.anim_frame(name, 0.0, 12, "#ff0000", 100),
                aura_mb.anim_frame(name, off_t.get(name, 1.0), 12, "#ff0000", 100), name)
        self.assertFalse(aura_mb.is_dynamic_mode("Static"))
        self.assertEqual(aura_mb.anim_frame("Static", 0.0, 12, "#ff0000", 100),
                         aura_mb.anim_frame("Static", 2.0, 12, "#ff0000", 100))


class TestRunnerRecovery(unittest.TestCase):
    def test_missing_temp_six_rounds_no_close_then_color(self):
        fake = FakeHid()
        temp = [None]
        clock = FakeClock(0.0)
        step = Stepper()
        mb = make_mb(temp={"t_low": 20.0, "t_high": 80.0})
        mb["sync"] = True
        mb["all"].update(mode=aura_mb.TEMP_MODE, brightness=100)
        mb = aura_mb.fill_cfg({"mb_led": mb})
        h = Harness(applied_mb=mb, read_temp=lambda src: temp[0], clock=clock,
                    wait=step.wait)
        runner = h.ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            runner.start()
            step.stop_evt = runner.stop_evt
            self.assertTrue(step.wait_done(1))
            for n in range(1, 6):
                step.allow(n)
                self.assertTrue(step.wait_done(n + 1))
            errs = [m for m in h.logs if "LED main theo nhiệt lỗi" in m]
            self.assertEqual(len(errs), 1)
            self.assertEqual(fake.opens, 1)
            self.assertEqual(fake.closes, 0)
            self.assertFalse(any(buf[1] == 0x40 for buf, _ in fake.snapshot()))
            temp[0] = 34.0
            step.allow(6)
            self.assertTrue(step.wait_done(7))
            packets = fake.snapshot()
            directs = [buf for buf, _ in packets if buf[1] == 0x40 and (buf[2] & 0x7F) == 0]
            self.assertTrue(directs)
            base = aura_mb.gradient(34.0, 20.0, 80.0, mb["temp"]["colors"])
            base = tuple(min(255, (v // 6) * 6) for v in base)
            self.assertEqual(tuple(directs[0][5:8]), base)
            self.assertEqual(len([m for m in h.logs if "LED main theo nhiệt lỗi" in m]), 1)
            step.stop_and_wake()
            runner.stop()

    def test_hid_error_closes_then_reopens_direct_and_resends(self):
        fake = FakeHid()
        clock = FakeClock(0.0)
        step = Stepper()
        mb = make_mb(temp={"t_low": 20.0, "t_high": 80.0})
        mb["sync"] = True
        mb["all"].update(mode=aura_mb.TEMP_MODE, brightness=100)
        mb = aura_mb.fill_cfg({"mb_led": mb})
        h = Harness(applied_mb=mb, read_temp=lambda src: 34.0, clock=clock,
                    wait=step.wait)
        runner = h.ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            runner.start()
            step.stop_evt = runner.stop_evt
            self.assertTrue(step.wait_done(1))
            self.assertEqual(fake.opens, 1)
            fake.raise_on_write = "HID write lỗi"
            clock.advance(31.0)
            for n in range(1, 5):
                step.allow(n)
                self.assertTrue(step.wait_done(n + 1))
            errs = [m for m in h.logs if "LED main theo nhiệt lỗi" in m]
            self.assertEqual(len(errs), 1)
            self.assertEqual(fake.closes, 1)
            self.assertEqual(fake.opens, 1)
            mark = len(fake.snapshot())
            fake.raise_on_write = False
            clock.advance(5.0)
            step.allow(5)
            self.assertTrue(step.wait_done(6))
            packets = fake.snapshot()
            self.assertEqual(fake.opens, 2)
            self.assertEqual(fake.closes, 1)
            self.assertEqual(len([m for m in h.logs if "LED main theo nhiệt lỗi" in m]), 1)
            after = packets[mark:]
            modes = [(i, buf) for i, (buf, _) in enumerate(after) if buf[1] == 0x35]
            directs = [(i, buf) for i, (buf, _) in enumerate(after) if buf[1] == 0x40]
            self.assertTrue(any(buf[5] == aura_mb.MODE_DIRECT for _, buf in modes))
            self.assertTrue(directs)
            first_direct = directs[0][0]
            self.assertTrue(any(i < first_direct and buf[5] == aura_mb.MODE_DIRECT
                                for i, buf in modes))
            base = aura_mb.gradient(34.0, 20.0, 80.0, mb["temp"]["colors"])
            base = tuple(min(255, (v // 6) * 6) for v in base)
            ch0 = [buf for _, buf in directs if (buf[2] & 0x7F) == 0]
            self.assertTrue(ch0)
            self.assertEqual(tuple(ch0[0][5:8]), base)
            step.stop_and_wake()
            runner.stop()


class TestRunnerLifecycle(unittest.TestCase):
    def test_stop_timeout_then_start_uses_new_event_and_old_thread_never_revives(self):
        fake = FakeHid()
        mb = all_sync("Static", "#ff0000", 100)
        h = Harness(applied_mb=mb, wait=None)
        runner = h.ctrl.mb_temp
        runner.STOP_TIMEOUT = 0.05
        gate, entered = threading.Event(), threading.Event()

        def wait(sec):
            entered.set()
            if not gate.wait(2.0):
                return
            time.sleep(0.002)

        runner._wait = wait
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                runner.start()
                self.assertTrue(entered.wait(2.0))
                evt_old, t_old = runner.stop_evt, runner.thread
                self.assertTrue(t_old.is_alive())
                runner.stop()
                self.assertTrue(t_old.is_alive())
                self.assertIs(runner.thread, t_old)
                self.assertTrue(evt_old.is_set())
                runner.start()
                # Luong cu chua thoat: chua duoc tao luong thu hai.
                self.assertIs(runner.thread, t_old)
                gate.set()
                self.assertTrue(wait_until(
                    lambda: runner.thread is not None and
                    runner.thread is not t_old and runner.running, 2.0))
                self.assertTrue(evt_old.is_set())
                self.assertIsNot(runner.stop_evt, evt_old)
                self.assertFalse(t_old.is_alive())
                time.sleep(0.02)
                self.assertTrue(runner.running)
            finally:
                gate.set()
                runner._wait = None
                runner.stop()

    def test_missing_temp_does_not_block_prism(self):
        fake = FakeHid()
        m = make_mb(g1={"plug": "argb", "mode": aura_mb.TEMP_MODE, "brightness": 100},
                    g2={"plug": "argb", "mode": aura_mb.PRISM_MODE, "brightness": 100},
                    g3={"plug": "argb", "off": True},
                    g4={"plug": "argb", "off": True})
        m["sync"] = False
        m["sel"] = "g1"
        m = aura_mb.fill_cfg({"mb_led": m})
        h = Harness(applied_mb=m, read_temp=lambda src: None, wait=None)
        runner = h.ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                runner.start()
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and (buf[2] & 0x7F) == 1
                                for buf, _ in fake.snapshot()), 2.0))
                self.assertTrue(wait_until(
                    lambda: len({tuple(buf[5:]) for buf, _ in fake.snapshot()
                                 if buf[1] == 0x40 and (buf[2] & 0x7F) == 1}) >= 2, 2.0))
                packets = fake.snapshot()
                self.assertFalse(any(buf[1] == 0x40 and (buf[2] & 0x7F) == 0
                                     for buf, _ in packets))
            finally:
                runner.stop()


class TestConcurrencyAndApply(unittest.TestCase):
    def test_apply_while_prism_runner_stops_first(self):
        fake = FakeHid(fw="AUMA0-TEST")
        prism = all_sync(aura_mb.PRISM_MODE, "#ff0050", 100)
        static = all_sync("Static", "#112233", 100)
        h = Harness(applied_mb=prism, draft_mb=static, wait=lambda s: None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            ctrl.mb_temp.start()
            self.assertTrue(wait_until(
                lambda: any(buf[1] == 0x40 for buf, _ in fake.snapshot()), 2.0))
            n0 = len(fake.snapshot())
            tid = threading.get_ident()
            res = ctrl.mb_led_apply()
            self.assertTrue(res["ok"])
            packets = fake.snapshot()[n0:]
            main_pos = [i for i, (_, t) in enumerate(packets) if t == tid]
            self.assertTrue(main_pos)
            first = main_pos[0]
            after = packets[first:]
            self.assertTrue(all(t == tid for _, t in after))
            self.assertFalse(any(buf[1] == 0x40 for buf, _ in after))
            self.assertFalse(any(buf[1] == 0x35 and buf[5] == aura_mb.MODE_DIRECT
                                 for buf, _ in after))
            self.assertEqual(after[-1][0][1], 0x3F)
            self.assertEqual(after[-1][0][2], 0x55)
            self.assertFalse(ctrl.mb_temp.running)
            n1 = len(fake.snapshot())
            time.sleep(0.03)
            self.assertEqual(len(fake.snapshot()), n1)

    def _blocks(self, packets):
        chunks, cur = [], []
        for buf, _ in packets:
            cur.append(buf)
            if buf[1] == 0x3F and buf[2] == 0x55:
                chunks.append(cur)
                cur = []
        self.assertEqual(cur, [])
        return chunks

    def test_two_concurrent_apply_sequences_stay_whole(self):
        fake = FakeHid(table=make_table(mb_leds=0), fw="AUMA0-TEST")
        fake.on_write = lambda buf, tid: time.sleep(0.002)
        a = aura_mb.AuraMainboard(log=lambda _m: None)
        m1 = all_sync("Static", "#010203", 100)
        m2 = all_sync("Breathing", "#040506", 100)
        with mock.patch.dict(sys.modules, {"hid": fake}):
            a.open()
            n0 = len(fake.snapshot())
            barrier = threading.Barrier(2)
            errs = []

            def run(cfg):
                try:
                    barrier.wait(2.0)
                    a.apply_cfg(cfg)
                except Exception as e:
                    errs.append(e)

            t1 = threading.Thread(target=run, args=(m1,))
            t2 = threading.Thread(target=run, args=(m2,))
            t1.start()
            t2.start()
            t1.join(5.0)
            t2.join(5.0)
            self.assertEqual(errs, [])
            chunks = self._blocks(fake.snapshot()[n0:])
            self.assertEqual(len(chunks), 2)
            expect = {0x01: (1, 2, 3), 0x02: (4, 5, 6)}
            seen = []
            for ch in chunks:
                self.assertEqual([b[1] for b in ch],
                                 [0x35] * 4 + [0x36, 0x3F])
                codes = {b[5] for b in ch[:4]}
                self.assertEqual(len(codes), 1)
                code = codes.pop()
                self.assertIn(code, expect)
                self.assertEqual(tuple(ch[4][5:8]), expect[code])
                seen.append(code)
            self.assertEqual(sorted(seen), [0x01, 0x02])

    def test_identify_rejects_while_busy_and_restart_runner(self):
        fake = FakeHid()
        mb = all_sync(aura_mb.PRISM_MODE, "#ff0050", 100)
        h = Harness(applied_mb=mb, draft_mb=mb)
        ctrl = h.ctrl
        runner = ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            orig_stop, orig_start = runner.stop, runner.start
            orig_apply = ctrl.aura.apply_cfg
            try:
                runner.start()
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 for buf, _ in fake.snapshot()), 2.0))
                events = []
                runner.stop = lambda: (events.append("stop"), orig_stop())[1]
                runner.start = lambda: (events.append("start"), orig_start())[1]
                ctrl.aura.apply_cfg = lambda *a, **k: (
                    events.append("apply"), orig_apply(*a, **k))[1]
                r1 = ctrl.mb_led_identify("g1")
                r2 = ctrl.mb_led_identify("g2")
                self.assertTrue(r1["ok"])
                self.assertFalse(r2["ok"])
                self.assertTrue(r2.get("error"))
                self.assertTrue(wait_until(
                    lambda: not any(t.name == "AuraIdentify" for t in threading.enumerate()
                                    if t is not threading.current_thread()), 5.0))
                self.assertTrue(wait_until(
                    lambda: runner.running and "start" in events, 1.0))
                self.assertIn("stop", events)
                self.assertIn("apply", events)
                self.assertLess(events.index("stop"), events.index("apply"))
                self.assertLess(events.index("apply"), events.index("start"))
                packets = fake.snapshot()
                self.assertFalse(any(buf[1] == 0x3F and buf[2] == 0x55
                                     for buf, _ in packets))
                self.assertFalse(any(buf[1] == 0x36 for buf, _ in packets))
                for buf, _ in packets:
                    if buf[1] == 0x35:
                        self.assertEqual(buf[5], aura_mb.MODE_DIRECT)
            finally:
                ctrl.aura.apply_cfg = orig_apply
                runner.stop = orig_stop
                runner.start = orig_start
                runner.stop()

    def test_detect_stops_runner_reapplies_applied_and_reenters_direct(self):
        fake = FakeHid()
        mb = all_sync("Static", "#00ff00", 100)
        draft = all_sync("Static", "#ff0000", 100)
        h = Harness(applied_mb=mb, draft_mb=draft, wait=lambda s: None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                ctrl.mb_temp.start()
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 for buf, _ in fake.snapshot()), 2.0))
                res = ctrl.mb_led_detect()
                self.assertTrue(res["ok"])
                mark = fake.open_marks[-1]
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and (buf[2] & 0x7F) == 0 and
                                tuple(buf[5:8]) == (0, 255, 0)
                                for buf, _ in fake.snapshot()[mark:]), 2.0))
                self.assertTrue(ctrl.mb_temp.running)
                packets = fake.snapshot()
                after = packets[mark:]
                self.assertEqual(ctrl.applied["mb_led"]["all"]["color"], "#00ff00")
                self.assertEqual(ctrl.applied["mb_led"]["all"]["mode"], "Static")
                self.assertFalse(any(buf[1] == 0x3F and buf[2] == 0x55
                                     for buf, _ in after))
                self.assertFalse(any(buf[1] == 0x36 for buf, _ in after))
                self.assertFalse(any(buf[1] == 0x40 and tuple(buf[5:8]) == (255, 0, 0)
                                     for buf, _ in after))
                ff = [i for i, (buf, _) in enumerate(after)
                      if buf[1] == 0x35 and buf[5] == aura_mb.MODE_DIRECT]
                dirs = [i for i, (buf, _) in enumerate(after) if buf[1] == 0x40]
                self.assertTrue(ff)
                self.assertTrue(dirs)
                self.assertLess(ff[0], dirs[0])
                self.assertEqual(fake.closed_writes, 0)
            finally:
                ctrl.mb_temp.stop()


class TestAula3Drawing(unittest.TestCase):
    def _ports_mb(self, g1_mode="Static", g2_mode="Chase",
                  g1_color="#ff0000", g2_color="#00ff00"):
        m = make_mb(g1={"plug": "argb", "color": g1_color, "brightness": 100,
                        "mode": g1_mode},
                    g2={"plug": "argb", "color": g2_color, "brightness": 100,
                        "mode": g2_mode},
                    g3={"plug": "argb", "off": True},
                    g4={"plug": "argb", "off": True})
        m["sync"] = False
        m["sel"] = "g1"
        return aura_mb.fill_cfg({"mb_led": m})

    @staticmethod
    def _frames(packets, ch):
        out = []
        for buf, _ in packets:
            if buf[1] == 0x40 and (buf[2] & 0x7F) == ch:
                n = buf[4]
                out.append([tuple(buf[5 + 3 * i:8 + 3 * i]) for i in range(n)])
        return out

    def test_aula3_per_port_styles_and_off_black(self):
        fake = FakeHid()
        h = Harness(applied_mb=self._ports_mb("Static", "Chase"), wait=None)
        runner = h.ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                runner.start()
                self.assertTrue(wait_until(
                    lambda: len({tuple(f) for f in self._frames(fake.snapshot(), 1)}) >= 2,
                    2.0))
                packets = fake.snapshot()
                ch0 = self._frames(packets, 0)
                ch1 = self._frames(packets, 1)
                self.assertTrue(ch0 and ch1)
                self.assertTrue(all(c == (255, 0, 0) for c in ch0[0]))
                self.assertTrue(any((0, 255, 0) in f for f in ch1))
                self.assertGreaterEqual(len({tuple(f) for f in ch1}), 2)
                for ch in (2, 3):
                    offs = self._frames(packets, ch)
                    self.assertTrue(offs)
                    for f in offs:
                        self.assertEqual(set(f), {(0, 0, 0)})
                for buf, _ in packets:
                    if buf[1] == 0x35:
                        self.assertEqual(buf[5], aura_mb.MODE_DIRECT)
                    self.assertNotEqual(buf[1], 0x36)
                    self.assertNotEqual(buf[1], 0x3F)
            finally:
                runner.stop()

    def test_aula3_static_sends_sparse(self):
        fake = FakeHid()
        m = all_sync("Static", "#ff0000", 100)
        h = Harness(applied_mb=m, wait=None)
        runner = h.ctrl.mb_temp
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                runner.start()
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 for buf, _ in fake.snapshot()), 2.0))
                time.sleep(0.05)
                n0 = len(fake.snapshot())
                time.sleep(0.4)
                self.assertEqual(len(fake.snapshot()), n0)
                self.assertTrue(wait_until(
                    lambda: len(fake.snapshot()) > n0, 1.5))
            finally:
                runner.stop()

    def test_aula3_all_off_apply_sends_black_without_runner(self):
        fake = FakeHid()
        m = make_mb(g1={"off": True}, g2={"off": True},
                    g3={"off": True}, g4={"off": True})
        h = Harness(applied_mb=m, draft_mb=m, wait=None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                res = ctrl.mb_led_apply()
                self.assertTrue(res["ok"])
                self.assertFalse(ctrl.mb_temp.running)
                packets = fake.snapshot()
                for ch in range(4):
                    frames = self._frames(packets, ch)
                    self.assertTrue(frames, ch)
                    for f in frames:
                        self.assertEqual(set(f), {(0, 0, 0)})
                self.assertFalse(any(buf[1] in (0x36, 0x3F) for buf, _ in packets))
                for buf, _ in packets:
                    if buf[1] == 0x35:
                        self.assertEqual(buf[5], aura_mb.MODE_DIRECT)
            finally:
                ctrl.mb_temp.stop()

    def test_aula3_dynamic_runs_at_prism_fps(self):
        fake = FakeHid()
        h = Harness(applied_mb=self._ports_mb("Static", "Rainbow"), wait=None)
        runner = h.ctrl.mb_temp
        waits = []

        def wait(sec):
            waits.append(sec)
            time.sleep(0.001)

        runner._wait = wait
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                runner.start()
                self.assertTrue(wait_until(lambda: bool(waits), 2.0))
                self.assertAlmostEqual(waits[0], 1.0 / aura_mb.PRISM_FPS, places=3)
            finally:
                runner.stop()

    def test_aula3_five_style_changes_send_new_direct_color(self):
        fake = FakeHid()
        mb = all_sync("Static", "#ff0000", 100)
        h = Harness(applied_mb=mb, draft_mb=mb, wait=None)
        ctrl = h.ctrl
        changes = [("Static", "#00ff00"), ("Breathing", "#0000ff"),
                   ("Flash", "#ffff00"), ("Chase", "#ff00ff"),
                   ("Nhấp nháy", "#00ffff")]
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                for mode, color in changes:
                    ctrl.cfg["mb_led"]["all"]["mode"] = mode
                    ctrl.cfg["mb_led"]["all"]["color"] = color
                    mark = len(fake.snapshot())
                    res = ctrl.mb_led_apply()
                    self.assertTrue(res["ok"])
                    want = aura_mb.hex2rgb(color)
                    self.assertTrue(wait_until(
                        lambda: any(buf[1] == 0x40 and
                                    tuple(buf[5:8]) == want
                                    for buf, _ in fake.snapshot()[mark:]), 1.5),
                                    f"{mode} {color} không gửi 0x40 đúng màu")
                    packets = fake.snapshot()[mark:]
                    self.assertFalse(any(buf[1] == 0x36 for buf, _ in packets))
                    self.assertFalse(any(buf[1] == 0x3F and buf[2] == 0x55
                                         for buf, _ in packets))
                    for buf, _ in packets:
                        if buf[1] == 0x35:
                            self.assertEqual(buf[5], aura_mb.MODE_DIRECT)
            finally:
                ctrl.mb_temp.stop()


class TestOnlyId(unittest.TestCase):
    def _cfg(self):
        old = make_mb(g1={"plug": "argb", "color": "#ff0000", "mode": "Static"},
                      g2={"plug": "argb", "color": "#00ff00", "mode": "Static"},
                      g3={"plug": "argb", "color": "#0000ff", "mode": "Static"},
                      g4={"plug": "argb", "color": "#ffff00", "mode": "Static"})
        old["sync"] = False
        old["sel"] = "g1"
        old = aura_mb.fill_cfg({"mb_led": old})
        draft = copy.deepcopy(old)
        draft["ports"]["g1"]["color"] = "#111111"
        draft["ports"]["g2"]["color"] = "#222222"
        draft["ports"]["g3"]["color"] = "#333333"
        draft["ports"]["g4"]["color"] = "#444444"
        return old, draft

    @staticmethod
    def _dir_colors(packets):
        out = {}
        for buf, _ in packets:
            if buf[1] == 0x40:
                out.setdefault((buf[2] & 0x7F), []).append(tuple(buf[5:8]))
        return out

    def test_only_id_aula3_redraws_ports_from_applied_no_draft_colors(self):
        fake = FakeHid()
        old, draft = self._cfg()
        h = Harness(applied_mb=old, draft_mb=draft)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                res = ctrl.mb_led_apply(only_id="g1")
                self.assertTrue(res["ok"])
                ap = ctrl.applied["mb_led"]
                self.assertEqual(ap["ports"]["g1"]["color"], "#111111")
                self.assertEqual(ap["ports"]["g2"]["color"], "#00ff00")
                self.assertEqual(ap["ports"]["g3"]["color"], "#0000ff")
                self.assertEqual(ap["ports"]["g4"]["color"], "#ffff00")
                self.assertIs(ap["sync"], False)
                packets = fake.snapshot()
                dirs = self._dir_colors(packets)
                self.assertEqual(dirs.get(0, [None])[0], (0x11, 0x11, 0x11))
                self.assertEqual(dirs.get(1, [None])[0], (0, 255, 0))
                self.assertEqual(dirs.get(2, [None])[0], (0, 0, 255))
                self.assertEqual(dirs.get(3, [None])[0], (255, 255, 0))
                self.assertFalse(any(buf[1] in (0x36, 0x3F) for buf, _ in packets))
                flat = [byte for buf, _ in packets for byte in buf]
                for draft_rgb in ((0x22, 0x22, 0x22), (0x33, 0x33, 0x33),
                                  (0x44, 0x44, 0x44)):
                    self.assertFalse(any(tuple(flat[i:i + 3]) == draft_rgb
                                         for i in range(len(flat) - 2)))
            finally:
                ctrl.mb_temp.stop()
        bad = ctrl.mb_led_apply(only_id="khong_co")
        self.assertFalse(bad["ok"])
        self.assertEqual(ctrl.applied["mb_led"]["ports"]["g1"]["color"], "#111111")

    def test_only_id_other_firmware_keeps_other_ports_slots(self):
        fake = FakeHid(table=make_table(mb_leds=0), fw="AUMA0-TEST")
        old, draft = self._cfg()
        h = Harness(applied_mb=old, draft_mb=draft)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            ctrl.aura.apply_cfg(copy.deepcopy(aura_mb.fill_cfg(ctrl.applied)))
            fake.packets.clear()
            res = ctrl.mb_led_apply(only_id="g1")
            self.assertTrue(res["ok"])
            ap = ctrl.applied["mb_led"]
            self.assertEqual(ap["ports"]["g1"]["color"], "#111111")
            self.assertEqual(ap["ports"]["g2"]["color"], "#00ff00")
            self.assertEqual(ap["ports"]["g3"]["color"], "#0000ff")
            self.assertEqual(ap["ports"]["g4"]["color"], "#ffff00")
            packets = [buf for buf, _ in fake.snapshot()]
            self.assertFalse(any(buf[1] == 0x40 for buf in packets))
            c36 = [buf for buf in packets if buf[1] == 0x36]
            self.assertTrue(c36)
            self.assertEqual((c36[0][2] << 8) | c36[0][3], 0x000F)
            self.assertEqual(tuple(c36[0][5:8]), (0x11, 0x11, 0x11))
            self.assertEqual(tuple(c36[0][8:11]), (0, 255, 0))
            self.assertEqual(tuple(c36[0][11:14]), (0, 0, 255))
            self.assertEqual(tuple(c36[0][14:17]), (255, 255, 0))
            flat = [byte for buf in packets for byte in buf]
            self.assertFalse(any(tuple(flat[i:i + 3]) == (0x22, 0x22, 0x22)
                                 for i in range(len(flat) - 2)))
            self.assertFalse(any(tuple(flat[i:i + 3]) == (0x33, 0x33, 0x33)
                                 for i in range(len(flat) - 2)))
            self.assertFalse(any(tuple(flat[i:i + 3]) == (0x44, 0x44, 0x44)
                                 for i in range(len(flat) - 2)))

    def test_only_id_sync_change_sets_applied_sync_false(self):
        fake = FakeHid()
        old, draft = self._cfg()
        old["sync"] = True
        old["all"].update(mode="Static", color="#ff0000", brightness=100)
        draft["sync"] = False
        h = Harness(applied_mb=old, draft_mb=draft)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                res = ctrl.mb_led_apply(only_id="g1")
                self.assertTrue(res["ok"])
                ap = ctrl.applied["mb_led"]
                self.assertIs(ap["sync"], False)
                self.assertEqual(ap["ports"]["g1"]["color"], "#111111")
                self.assertEqual(ap["ports"]["g2"]["color"], "#00ff00")
                dirs = self._dir_colors(fake.snapshot())
                self.assertEqual(dirs.get(0, [None])[0], (0x11, 0x11, 0x11))
                self.assertEqual(dirs.get(1, [None])[0], (0, 255, 0))
            finally:
                ctrl.mb_temp.stop()


class TestApplyRollback(unittest.TestCase):
    def test_apply_failure_keeps_applied_and_saved_then_runner_resends_old(self):
        fake = FakeHid()
        old = all_sync("Static", "#00ff00", 100)
        old["fw"] = "AULA3-AR36-0106"
        draft = all_sync("Static", "#ff0000", 100)
        h = Harness(applied_mb=old, draft_mb=draft, wait=None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                ctrl.aura.open()
                fake.raise_on_write = True
                res = ctrl.mb_led_apply()
                self.assertFalse(res["ok"])
                self.assertEqual(h.saved, 0)
                self.assertEqual(h.ram_calls, [])
                self.assertEqual(ctrl.applied["mb_led"]["all"]["color"], "#00ff00")
                self.assertEqual(ctrl.cfg["mb_led"]["all"]["color"], "#ff0000")
                self.assertTrue(ctrl.mb_temp.running)
                fake.raise_on_write = False
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and tuple(buf[5:8]) == (0, 255, 0)
                                for buf, _ in fake.snapshot()), 2.0))
            finally:
                fake.raise_on_write = False
                ctrl.mb_temp.stop()

    def test_startup_error_starts_runner_and_recovers(self):
        fake = FakeHid()
        old = all_sync("Static", "#00ff00", 100)
        old["fw"] = "AULA3-AR36-0106"
        h = Harness(applied_mb=old, wait=None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                fake.fail_open = True
                ctrl._connect_and_restore_aura()
                self.assertTrue(ctrl.mb_temp.running)
                fake.fail_open = False
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and tuple(buf[5:8]) == (0, 255, 0)
                                for buf, _ in fake.snapshot()), 3.0))
            finally:
                fake.fail_open = False
                ctrl.mb_temp.stop()

    def test_boot_reapply_error_starts_runner(self):
        fake = FakeHid()
        old = all_sync("Static", "#00ff00", 100)
        old["fw"] = "AULA3-AR36-0106"
        h = Harness(applied_mb=old, wait=None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                fake.fail_open = True
                ctrl._boot_led_reapply()
                self.assertTrue(ctrl.mb_temp.running)
            finally:
                fake.fail_open = False
                ctrl.mb_temp.stop()

    def test_detect_error_starts_runner_again(self):
        fake = FakeHid()
        old = all_sync("Static", "#00ff00", 100)
        old["fw"] = "AULA3-AR36-0106"
        h = Harness(applied_mb=old, draft_mb=old, wait=None)
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                ctrl.mb_temp.start()
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 for buf, _ in fake.snapshot()), 2.0))
                fake.fail_open = True
                res = ctrl.mb_led_detect()
                self.assertFalse(res["ok"])
                self.assertTrue(ctrl.mb_temp.running)
                fake.fail_open = False
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and tuple(buf[5:8]) == (0, 255, 0)
                                for buf, _ in fake.snapshot()), 3.0))
            finally:
                fake.fail_open = False
                ctrl.mb_temp.stop()

    def test_rescan_all_restores_aura_and_restarts_runner(self):
        fake = FakeHid()
        old = all_sync("Static", "#00ff00", 100)
        old["fw"] = "AULA3-AR36-0106"
        h = Harness(applied_mb=old, wait=None)
        ctrl = h.ctrl
        ctrl._connect_mb_lcd = lambda apply_saved=False: None
        ctrl.turzx_runner = types.SimpleNamespace(restart=lambda: None)
        ctrl.fan_runner = types.SimpleNamespace(redetect=lambda: None)
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                self.assertTrue(ctrl.rescan_all()["ok"])
                self.assertTrue(wait_until(
                    lambda: any(buf[1] == 0x40 and tuple(buf[5:8]) == (0, 255, 0)
                                for buf, _ in fake.snapshot()) and ctrl.mb_temp.running, 2.0))
            finally:
                ctrl.mb_temp.stop()

    def test_old_firmware_still_uses_hardware_effect_and_commit(self):
        fake = FakeHid(table=make_table(mb_leds=0), fw="AUMA0-TEST")
        a = aura_mb.AuraMainboard(log=lambda _m: None)
        m = all_sync("Static", "#112233", 100)
        with mock.patch.dict(sys.modules, {"hid": fake}):
            out = a.apply_cfg(m)
            packets = fake.snapshot()
            codes = [buf[5] for buf, _ in packets if buf[1] == 0x35]
            self.assertTrue(codes)
            self.assertTrue(all(c == aura_mb.EFFECT_CODE["Static"] for c in codes))
            c36 = [buf for buf, _ in packets if buf[1] == 0x36]
            self.assertTrue(c36)
            self.assertEqual(tuple(c36[0][5:8]), aura_mb.scale(aura_mb.hex2rgb("#112233"), 100))
            self.assertTrue(any(buf[1] == 0x3F and buf[2] == 0x55 for buf, _ in packets))
            self.assertFalse(any(buf[1] == 0x40 for buf, _ in packets))
            self.assertTrue(any(x.endswith("=Static") for x in out))
        self.assertFalse(aura_mb.needs_runner(all_sync("Static"), "AUMA0-TEST"))
        self.assertTrue(aura_mb.needs_runner(all_sync(aura_mb.TEMP_MODE), "AUMA0-TEST"))
        self.assertTrue(aura_mb.needs_runner(all_sync("Static"), "AULA3-AR36-0106"))


class TestDynamicLighting(unittest.TestCase):
    def _tree(self, top=1, names=None, values=None):
        base = aura_mb.LIGHTING_REG_PATH
        tree = {}
        if top is not None:
            tree[(base, "AmbientLightingEnabled")] = top
        if names is not None:
            tree[(base + r"\Devices", None)] = names
        for nm, val in (values or {}).items():
            tree[(base + "\\Devices\\" + nm, "AmbientLightingEnabled")] = val
        calls = []

        def read(path, name):
            calls.append((path, name))
            return tree.get((path, name))
        return read, calls

    def test_reads_case_insensitive_device_and_never_writes(self):
        name = "HID_DEV_VID_0b05&PID_1bed_{ABC}"
        read, calls = self._tree(top=1, names=["Other", name], values={name: 1})
        self.assertTrue(aura_mb.windows_dynamic_lighting(read))
        self.assertTrue(all(name is None or isinstance(name, str) for _, name in calls))
        for top, names, values in (
            (0, ["VID_0B05&PID_1BED"], {"VID_0B05&PID_1BED": 1}),
            (None, ["VID_0B05&PID_1BED"], {"VID_0B05&PID_1BED": 1}),
            (1, ["VID_0B05&PID_1BED"], {"VID_0B05&PID_1BED": 0}),
            (1, ["VID_0B05&PID_1BEF"], {"VID_0B05&PID_1BEF": 1}),
            (1, None, {}),
        ):
            read, _ = self._tree(top=top, names=names, values=values)
            self.assertFalse(aura_mb.windows_dynamic_lighting(read))

        def boom(path, name):
            raise OSError("registry lỗi")
        self.assertFalse(aura_mb.windows_dynamic_lighting(boom))
        with mock.patch.object(aura_mb.sys, "platform", "linux"):
            self.assertFalse(aura_mb.windows_dynamic_lighting())

    def test_apply_result_and_log_once_per_session(self):
        fake = FakeHid()
        h = Harness()
        ctrl = h.ctrl
        with mock.patch.dict(sys.modules, {"hid": fake}):
            try:
                with mock.patch.object(aura_mb, "windows_dynamic_lighting", return_value=True):
                    r1 = ctrl.mb_led_apply()
                    r2 = ctrl.mb_led_apply()
                self.assertTrue(r1["ok"])
                self.assertIs(r1["dynamic_lighting"], True)
                self.assertIs(r2["dynamic_lighting"], True)
                msgs = [m for m in h.logs if "Windows Dynamic Lighting" in m]
                self.assertEqual(len(msgs), 1)
                self.assertEqual(msgs[0], "Windows Dynamic Lighting đang bật cho bộ Aura, "
                                          "có thể giành quyền điều khiển LED main với Astryx.")
                with mock.patch.object(aura_mb, "windows_dynamic_lighting", return_value=False):
                    r3 = ctrl.mb_led_apply()
                self.assertIs(r3["dynamic_lighting"], False)
                self.assertEqual(len([m for m in h.logs if "Windows Dynamic Lighting" in m]), 1)
            finally:
                ctrl.mb_temp.stop()


if __name__ == "__main__":
    unittest.main()
