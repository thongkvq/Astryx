#!/usr/bin/env python3
"""Ghi hanh vi `TurzxRunner` (`turzx_screen.py:4551`) cho parity Rust.

Moi dong JSONL la mot kich ban: cau hinh da ap dung / ban nhap, nguon du lieu gia
(tra `(data, reg)` nhu `DataFeed.build`), man gia co kich ban loi/treo, dong ho
gia, cac thao tac (`run`, `open`, `setup`, `frames_tick`, `stream_tick`, ...).
Ket qua ghi lai: chuoi lenh toi man (ten, co anh, dinh dang, chat luong, co khoi
video, thoi diem), log, danh sach lan ngu, lan doc nguon, lich su va `info`.

Cung seed -> cung file JSONL tung byte va cung file video gia trong
`rust/target/parity-dev-runner/<seed>/`. Khong ghi diem anh (bo ve Python va
Rust khac nhau ve khu rang cua chu).
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
import os
import random
import sys
import time
from collections import OrderedDict

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import turzx_screen as TS  # noqa: E402

STAMP = 1_766_000_000.0
SEED = 1
MEDIA_ROOT = "rust/target/parity-dev-runner"
DEFAULT_CHUNK = 202752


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


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class FakeTime:
    def __init__(self, mono: float = 0.0, wall: float = STAMP):
        self.mono = float(mono)
        self.wall = float(wall)
        self.sleeps: list[float] = []

    def monotonic(self):
        return self.mono

    def time(self):
        return self.wall

    def perf_counter(self):
        return self.mono

    def sleep(self, d):
        d = float(d)
        self.sleeps.append(d)
        self.mono += d
        self.wall += d


# Lop loi gia dat ten giong ban that de `type(exc).__name__` khop nhanh xu ly.
class DeviceError(Exception):
    pass


class DeviceNotFound(Exception):
    pass


class DeviceBusy(Exception):
    pass


class DeviceLost(Exception):
    pass


class USBError(Exception):
    pass


EXC = {
    "DeviceError": DeviceError,
    "DeviceNotFound": DeviceNotFound,
    "DeviceBusy": DeviceBusy,
    "DeviceLost": DeviceLost,
    "USBError": USBError,
    "ValueError": ValueError,
    "RuntimeError": RuntimeError,
    "OSError": OSError,
}


class RunStop:
    """Giong `threading.Event` nhung `wait` chi ngu dong ho gia."""

    def __init__(self, driver):
        self.d = driver
        self.external = False
        self.limit = None

    def is_set(self):
        if self.external:
            return True
        return self.limit is not None and self.d.iter_count >= self.limit

    def set(self):
        self.external = True

    def clear(self):
        self.external = False

    def wait(self, timeout):
        self.d.clock.sleep(float(timeout))
        return self.is_set()


class FakeCtrl:
    def __init__(self, d):
        self.d = d
        self._turzx_feed = FakeFeed(d)
        self._cpu_temp = None
        self._cpu_clock = None
        self._fan_snap = []
        self._gpu_sample = {}

    @property
    def applied(self):
        return self.d.applied

    @property
    def cfg(self):
        return self.d.draft


class FakeFeed:
    def __init__(self, d):
        self.d = d

    def build(self, now=None):
        if now is None:
            now = self.d.clock.mono
        self.d.feed_calls.append(float(now))
        entries = self.d.feed or []
        if not entries:
            return OrderedDict(), OrderedDict()
        idx = min(self.d.feed_idx, len(entries) - 1)
        self.d.feed_idx += 1
        entry = entries[idx] or {}
        if "err" in entry:
            raise RuntimeError(str(entry["err"]))
        data = copy.deepcopy(entry.get("data") or {})
        reg = copy.deepcopy(entry.get("reg") or {})
        return OrderedDict(data.items()), OrderedDict(reg.items())


class FakeScreen:
    def __init__(self, d, spec):
        self.d = d
        self.spec = spec or {}
        self.pos: dict[str, int] = {}

    def _next(self, name, default):
        seq = self.spec.get(name)
        if isinstance(seq, list) and seq:
            idx = self.pos.get(name, 0)
            if idx < len(seq):
                self.pos[name] = idx + 1
                e = seq[idx]
                if isinstance(e, dict):
                    return e
        return default

    @staticmethod
    def _is_err(resp):
        return isinstance(resp, dict) and "err" in resp

    def _finish(self, cmd, resp, raise_on_error=True):
        err = self._is_err(resp)
        if err:
            cmd["ok"] = False
            cmd["err"] = str(resp.get("err"))
            cmd["msg"] = str(resp.get("msg", ""))
        else:
            cmd["ok"] = True
        self.d.commands.append(cmd)
        if isinstance(resp, dict) and resp.get("stop"):
            self.d.stop.external = True
        if err and raise_on_error:
            kind = str(resp.get("err"))
            cls = EXC.get(kind)
            if cls is None:
                raise AssertionError(f"loai loi la: {kind!r}")
            raise cls(str(resp.get("msg", "")))

    def _base(self, name):
        return {"name": name, "t": self.d.clock.mono, "wall": self.d.clock.wall}

    def open(self):
        resp = self.spec.get("open")
        if not isinstance(resp, dict):
            resp = {"ok": "turzx_test"}
        cmd = self._base("open")
        fw = ""
        if not self._is_err(resp):
            raw = resp.get("ok", "")
            fw = raw if isinstance(raw, str) else ("" if raw is True else str(raw))
            cmd["firmware"] = fw
        self._finish(cmd, resp)
        return fw

    def close(self):
        resp = self._next("close", {"ok": True})
        cmd = self._base("close")
        self._finish(cmd, resp, raise_on_error=False)

    def brightness(self, level):
        resp = self._next("brightness", {"ok": True})
        cmd = self._base("brightness")
        cmd["level"] = int(level)
        self._finish(cmd, resp)
        return b""

    def show_landscape(self, img, fmt="jpeg", quality=90):
        resp = self._next("show", {"ok": True})
        cmd = self._base("show")
        cmd["w"] = int(img.width)
        cmd["h"] = int(img.height)
        cmd["fmt"] = str(fmt)
        cmd["quality"] = int(quality)
        self._finish(cmd, resp)
        return b""

    def start_stream(self, fps=25, brightness=None):
        resp = self._next("start_stream", {"ok": DEFAULT_CHUNK})
        cmd = self._base("start_stream")
        cmd["fps"] = int(fps)
        cmd["brightness"] = None if brightness is None else int(brightness)
        if not self._is_err(resp):
            cmd["chunk_size"] = int(resp.get("ok", DEFAULT_CHUNK))
        self._finish(cmd, resp)
        return cmd.get("chunk_size")

    def feed(self, chunk, last=False):
        resp = self._next("feed", {"ok": 0})
        cmd = self._base("feed")
        cmd["len"] = len(chunk)
        cmd["last"] = bool(last)
        cmd["sha256"] = sha256_hex(bytes(chunk))
        if not self._is_err(resp):
            cmd["depth"] = int(resp.get("ok", 0))
        self._finish(cmd, resp)
        return cmd.get("depth")

    def stream_status(self):
        resp = self._next("stream_status", {"ok": 0})
        cmd = self._base("stream_status")
        if not self._is_err(resp):
            cmd["depth"] = int(resp.get("ok", 0))
        self._finish(cmd, resp)
        return cmd.get("depth")

    def clear_overlay(self):
        resp = self._next("clear_overlay", {"ok": True})
        cmd = self._base("clear_overlay")
        self._finish(cmd, resp)

    def stop_stream(self):
        # Khong duoc runner goi truc tiep; `close` lo viec do.
        self.d.commands.append({"name": "stop_stream", "t": self.d.clock.mono,
                                "wall": self.d.clock.wall, "ok": True})


class Driver:
    def __init__(self, scen):
        self.scen = scen
        clk = scen.get("clock") or {}
        self.clock = FakeTime(clk.get("mono", 0.0), clk.get("wall", STAMP))
        self.logs: list[str] = []
        self.commands: list[dict] = []
        self.feed_calls: list[float] = []
        self.chunks: list[dict] = []
        self.iter_count = 0
        self.loop_mode = False
        self.mutations: dict[int, list[dict]] = {}
        for m in scen.get("mutations") or []:
            self.mutations.setdefault(int(m.get("at", 0)), []).append(m)
        initial = scen.get("initial") or {}
        app = initial.get("applied")
        self.applied = {} if app is None else {"turzx": copy.deepcopy(app)}
        draft = initial.get("draft")
        self.draft = {} if draft is None else {"turzx": copy.deepcopy(draft)}
        self.feed = initial.get("feed") or [{"data": {}, "reg": {}}]
        self.feed_idx = 0
        screen = scen.get("screen") or {}
        self.attempts = screen.get("attempts") or [{"open": {"ok": "turzx_test"}}]
        self.attempt_idx = 0
        self.stop = RunStop(self)
        self.runner = None
        self.ctrl = FakeCtrl(self)

    def make_screen(self):
        idx = min(self.attempt_idx, len(self.attempts) - 1)
        self.attempt_idx += 1
        return FakeScreen(self, self.attempts[idx] if self.attempts else {})

    def apply_mutations(self, n):
        for m in self.mutations.get(n, []):
            if "applied" in m:
                val = m["applied"]
                self.applied = {} if val is None else {"turzx": copy.deepcopy(val)}
            if "draft" in m:
                val = m["draft"]
                self.draft = {} if val is None else {"turzx": copy.deepcopy(val)}
            if m.get("restart"):
                self.runner.restart()

    def current_layout(self, cfg):
        layouts = cfg.get("layouts") or {}
        active = str(cfg.get("active") or "")
        layout = layouts.get(active) if isinstance(layouts, dict) else None
        if layout is None:
            layout = next(iter(layouts.values()), TS._blank_layout()) if isinstance(layouts, dict) else TS._blank_layout()
        return layout


def run_scenario(scen):
    d = Driver(scen)
    TS.time = d.clock
    runner = TS.TurzxRunner(
        d.ctrl,
        log=d.logs.append,
        device_factory=d.make_screen,
    )
    d.runner = runner
    runner._stop = d.stop
    orig_snapshot = runner._snapshot_cfg

    def hooked_snapshot():
        if d.loop_mode:
            d.iter_count += 1
            d.apply_mutations(d.iter_count)
        return orig_snapshot()

    runner._snapshot_cfg = hooked_snapshot
    infos = []
    for op in scen.get("ops") or []:
        d.stop.external = False
        kind = op.get("op")
        now = float(op.get("now", d.clock.mono))
        if kind == "run":
            n = int(op.get("iters", 1))
            d.stop.limit = d.iter_count + n
            d.stop.external = False
            d.loop_mode = True
            try:
                runner._run()
            finally:
                d.loop_mode = False
                d.stop.limit = None
                d.stop.external = False
        elif kind == "restart":
            runner.restart()
        elif kind == "stop":
            runner.stop()
            d.stop.external = True
        elif kind == "open":
            cfg = runner._snapshot_cfg()
            runner._open_screen(cfg, now)
        elif kind == "setup":
            cfg = runner._snapshot_cfg()
            layout = d.current_layout(cfg)
            runner._setup_screen(cfg, layout, now)
        elif kind == "stream_tick":
            cfg = runner._snapshot_cfg()
            layout = d.current_layout(cfg)
            runner._stream_tick(runner._screen, layout, cfg, now)
        elif kind == "frames_tick":
            cfg = runner._snapshot_cfg()
            layout = d.current_layout(cfg)
            runner._frames_tick(runner._screen, layout, cfg, now)
        elif kind == "send_overlay":
            cfg = runner._snapshot_cfg()
            layout = d.current_layout(cfg)
            data = runner._data_now(now, layout)
            runner._send_overlay(runner._screen, layout, cfg, data, now)
        elif kind == "data_now":
            cfg = runner._snapshot_cfg()
            layout = d.current_layout(cfg)
            runner._data_now(now, layout)
        elif kind == "next_chunk":
            for _ in range(int(op.get("n", 1))):
                chunk, last = runner._next_chunk()
                d.chunks.append({
                    "len": len(chunk),
                    "last": bool(last),
                    "sha256": sha256_hex(bytes(chunk)),
                })
        elif kind == "close":
            runner._close_screen()
        else:
            raise AssertionError(f"op la: {kind!r}")
        infos.append(runner.info())
    return enc({
        "commands": d.commands,
        "logs": d.logs,
        "sleeps": d.clock.sleeps,
        "feed_calls": d.feed_calls,
        "chunks": d.chunks,
        "infos": infos,
        "history": runner.history.snapshot(),
    })


# ===========================================================================
# Helper tao kich ban
# ===========================================================================
SCENARIOS: list[dict] = []
NAMES: set[str] = set()


def ok(v=True):
    return {"ok": v}


def err(kind, msg=None):
    e = {"err": kind}
    e["msg"] = msg if msg is not None else f"giả lập {kind}"
    return e


def layout_bar(name, orient, sources, graphs=(), bg=None):
    widgets = []
    y = 20
    width = 420 if orient == "landscape" else 300
    for i, src in enumerate(sources):
        widgets.append({
            "id": f"b{i}", "type": "bar", "x": 20, "y": y, "w": width, "h": 40,
            "z": i, "props": {"source": src, "min": 0, "max": 120},
        })
        y += 60
    for j, src in enumerate(graphs):
        widgets.append({
            "id": f"g{j}", "type": "graph", "x": 20, "y": y,
            "w": 520 if orient == "landscape" else 320, "h": 160,
            "z": len(sources) + j,
            "props": {"source": src, "seconds": 10, "min": 0, "max": 120},
        })
        y += 180
    return {
        "name": name,
        "orient": orient,
        "background": bg or {"type": "color", "value": "#102030"},
        "widgets": widgets,
    }


def norm_cfg(cfg):
    wrapper = {"turzx": copy.deepcopy(cfg)}
    TS.fill_cfg(wrapper)
    return wrapper["turzx"]


def make_cfg(layouts, active, **kw):
    cfg = {
        "enabled": True,
        "brightness": 80,
        "rotate": 0,
        "fps": 2,
        "quota_state": "",
        "active": active,
        "layouts": layouts,
    }
    cfg.update(kw)
    return norm_cfg(cfg)


def feed_entry(data=None, labels=None, reg=None, err_msg=None):
    if err_msg is not None:
        return {"err": err_msg}
    entry = {"data": copy.deepcopy(data or {})}
    if reg is None:
        reg = {k: {"label": v, "unit": "", "group": ""} for k, v in (labels or {}).items()}
    entry["reg"] = copy.deepcopy(reg)
    return entry


def attempt(open_resp=None, **methods):
    a = {"open": copy.deepcopy(open_resp) if open_resp is not None else {"ok": "turzx_test"}}
    a.update(methods)
    return a


def mut(at, **kw):
    m = {"at": int(at)}
    m.update(kw)
    return m


def run_op(iters):
    return {"op": "run", "iters": int(iters)}


def add_case(name, cfg_applied, ops, *, cfg_draft=None, attempts=None,
             feed=None, mutations=None, mono=0.0, wall=STAMP):
    if name in NAMES:
        raise AssertionError(f"trung ten case: {name}")
    NAMES.add(name)
    scen = {
        "name": name,
        "clock": {"mono": float(mono), "wall": float(wall)},
        "initial": {
            "applied": None if cfg_applied is None else copy.deepcopy(cfg_applied),
            "draft": None if cfg_draft is None else copy.deepcopy(cfg_draft),
            "feed": copy.deepcopy(feed) if feed is not None else [feed_entry()],
        },
        "screen": {"attempts": copy.deepcopy(attempts) if attempts is not None
                   else [attempt()]},
        "mutations": copy.deepcopy(mutations or []),
        "ops": copy.deepcopy(ops),
    }
    SCENARIOS.append(scen)


def video_rel(name):
    return f"{MEDIA_ROOT}/{SEED}/{name}"


def vlayout(name, video_name):
    return layout_bar(
        name, "landscape", ["cpu_temp"], (),
        bg={"type": "video", "value": video_rel(video_name), "fit": "cover"},
    )


# ===========================================================================
# Ca co dinh
# ===========================================================================
def build_fixed():
    la = layout_bar("Bố cục A", "landscape", ["cpu_temp"])
    lb = layout_bar("Bố cục B", "landscape", ["gpu_temp"])
    lp = layout_bar("Bố cục dọc", "portrait", ["cpu_temp"])
    lg = layout_bar("Bố cục graph", "landscape", ["cpu_temp"], ["gpu_temp"])
    lv = vlayout("Video", "v_loop.h264")
    lv_big = vlayout("Video lớn", "v_big.h264")
    lv_small = vlayout("Video nhỏ", "v_small.h264")
    lv_missing = layout_bar(
        "Video thiếu", "landscape", ["cpu_temp"], (),
        bg={"type": "video", "value": video_rel("khong-co.h264"), "fit": "cover"},
    )
    cfg_a = make_cfg({"a": la}, "a")
    cfg_b = make_cfg({"b": lb}, "b")
    cfg_ab = make_cfg({"a": la, "b": lb}, "a")
    cfg_p = make_cfg({"p": lp}, "p")
    cfg_g = make_cfg({"g": lg}, "g")
    cfg_v = make_cfg({"v": lv}, "v")
    cfg_vbig = make_cfg({"v": lv_big}, "v")
    cfg_vsmall = make_cfg({"v": lv_small}, "v")
    cfg_vmiss = make_cfg({"v": lv_missing}, "v")
    data1 = {"cpu_temp": 55.4, "gpu_temp": 44.2}
    data2 = {"cpu_temp": 61.7, "gpu_temp": 48.8}
    data3 = {"cpu_temp": 47.2, "gpu_temp": 39.1}
    reg = {
        "cpu_temp": {"label": "Nhiệt độ CPU", "unit": "°C", "group": "CPU"},
        "gpu_temp": {"label": "Nhiệt độ GPU", "unit": "°C", "group": "GPU"},
    }

    # -- chua cam man / man ban --
    add_case("missing_forever", cfg_a, [run_op(3)],
             attempts=[attempt(open=err("DeviceNotFound", "không thấy màn TURZX"))])
    add_case("missing_then_ok", cfg_a, [run_op(12)],
             attempts=[attempt(open=err("DeviceNotFound", "không thấy màn TURZX")), attempt()])
    add_case("busy_then_ok", cfg_a, [run_op(12)],
             attempts=[attempt(open=err("DeviceBusy", "TURZX.exe đang giữ")), attempt()])
    add_case("open_generic_error", cfg_a, [run_op(2)],
             attempts=[attempt(open=err("ValueError", "lỗi lạ"))])
    add_case("open_usb_error", cfg_a, [run_op(2)],
             attempts=[attempt(open=err("USBError", "USB lỗi khi mở"))])
    add_case("open_lost", cfg_a, [run_op(2)],
             attempts=[attempt(open=err("DeviceLost", "màn bị rút"))])
    add_case("open_error", cfg_a, [run_op(2)],
             attempts=[attempt(open=err("DeviceError", "lỗi chung"))])

    # -- tat trong cau hinh --
    cfg_off = make_cfg({"a": la}, "a", enabled=False)
    add_case("disabled_initial", cfg_off, [run_op(3)])
    cfg_on2 = make_cfg({"a": la}, "a", enabled=True)
    add_case("enable_after_disabled", cfg_off, [run_op(4)],
             mutations=[mut(2, applied=cfg_on2)])
    add_case("disable_while_running", cfg_a, [run_op(4)],
             mutations=[mut(2, applied=cfg_off)])
    add_case("disabled_then_enable_other", cfg_off, [run_op(5)],
             mutations=[mut(3, applied=cfg_b)])

    # -- doi giao dien / do sang / xoay / fps khi dang chay --
    add_case("layout_change_once", cfg_ab, [run_op(3)],
             mutations=[mut(2, applied=make_cfg({"a": la, "b": lb}, "b"))])
    add_case("layout_change_many", cfg_ab, [run_op(5)],
             mutations=[
                 mut(2, applied=make_cfg({"a": la, "b": lb}, "b")),
                 mut(3, applied=make_cfg({"a": la, "b": lb}, "a")),
                 mut(4, applied=make_cfg({"a": la, "b": lb}, "b")),
             ])
    add_case("rotate_change", cfg_a, [run_op(3)],
             mutations=[mut(2, applied=make_cfg({"a": la}, "a", rotate=90))])
    add_case("rotate_cycle", cfg_a, [run_op(5)],
             mutations=[
                 mut(2, applied=make_cfg({"a": la}, "a", rotate=90)),
                 mut(3, applied=make_cfg({"a": la}, "a", rotate=180)),
                 mut(4, applied=make_cfg({"a": la}, "a", rotate=270)),
             ])
    add_case("brightness_change", cfg_a, [run_op(3)],
             mutations=[mut(2, applied=make_cfg({"a": la}, "a", brightness=35))])
    add_case("fps_change", cfg_a, [run_op(3)],
             mutations=[mut(2, applied=make_cfg({"a": la}, "a", fps=5))])
    add_case("portrait_layout", cfg_p, [run_op(2)])
    add_case("portrait_rotate", make_cfg({"p": lp}, "p", rotate=90), [run_op(2)])
    add_case("config_same_replaced", cfg_a, [run_op(3)],
             mutations=[mut(2, applied=make_cfg({"a": la}, "a"))])
    add_case("draft_fallback_then_applied", None, [run_op(4)],
             cfg_draft=cfg_a,
             mutations=[mut(3, applied=cfg_b)])
    add_case("applied_missing_then_draft_changes", None, [run_op(4)],
             cfg_draft=cfg_a,
             mutations=[mut(2, draft=cfg_b)])
    add_case("disabled_toggle_restart", cfg_off, [run_op(5)],
             mutations=[mut(2, applied=cfg_a), mut(3, applied=cfg_off),
                        mut(4, applied=cfg_a)])

    # -- du lieu dung yen / doi / loi --
    add_case("data_static", cfg_a, [run_op(3)],
             feed=[feed_entry(data1, reg=reg)])
    add_case("data_changes_each_sec", cfg_a, [run_op(5)],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg),
                   feed_entry(data3, reg=reg)])
    add_case("data_error_once", cfg_g, [run_op(3)],
             feed=[feed_entry(err_msg="hỏng cảm biến"), feed_entry(data1, reg=reg)])
    add_case("data_error_persistent", cfg_g, [run_op(4)],
             feed=[feed_entry(err_msg="hỏng cảm biến")])
    add_case("data_error_after_ok", cfg_g, [run_op(5)],
             feed=[feed_entry(data1, reg=reg), feed_entry(err_msg="mất kết nối"),
                   feed_entry(data2, reg=reg)])
    add_case("history_graph_only_used", cfg_g, [run_op(5)],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg),
                   feed_entry(data3, reg=reg)])
    add_case("data_missing_source", cfg_a, [run_op(3)],
             feed=[feed_entry({"gpu_temp": 40.0}, reg=reg), feed_entry(data1, reg=reg)])

    # -- video / stream --
    add_case("video_from_start_loop", cfg_v, [run_op(8)],
             attempts=[attempt(start_stream=[ok(4096)])])
    add_case("video_chunk_zero_default", cfg_vbig, [run_op(4)],
             attempts=[attempt(start_stream=[ok(0)])])
    add_case("video_chunk_negative", cfg_vsmall, [run_op(3)],
             attempts=[attempt(start_stream=[ok(-5)])])
    add_case("video_chunk_large", cfg_v, [run_op(3)],
             attempts=[attempt(start_stream=[ok(202752)])])
    add_case("image_to_video", cfg_a, [run_op(7)],
             mutations=[mut(2, applied=make_cfg({"v": lv}, "v"))],
             attempts=[attempt(), attempt(start_stream=[ok(4096)])])
    add_case("video_to_image", cfg_v, [run_op(4)],
             mutations=[mut(3, applied=cfg_a)],
             attempts=[attempt(start_stream=[ok(4096)]), attempt()])
    add_case("video_to_portrait", cfg_v, [run_op(4)],
             mutations=[mut(2, applied=cfg_p)],
             attempts=[attempt(start_stream=[ok(2048)]), attempt()])
    add_case("video_missing_file", cfg_vmiss, [run_op(2)])
    add_case("stream_buffer_full", cfg_v, [run_op(2)],
             attempts=[attempt(start_stream=[ok(4096)],
                               feed=[ok(4)],
                               stream_status=[ok(5), ok(4), ok(3)])])
    add_case("stream_stop_mid_drain", cfg_v, [run_op(3)],
             attempts=[attempt(start_stream=[ok(4096)],
                               feed=[ok(5)],
                               stream_status=[{"ok": 5, "stop": True}])])
    add_case("stream_feed_error", cfg_v, [run_op(3)],
             attempts=[attempt(start_stream=[ok(4096)],
                               feed=[err("DeviceLost", "rút cáp")])])
    add_case("stream_generic_error", cfg_v, [run_op(3)],
             attempts=[attempt(start_stream=[ok(4096)],
                               feed=[err("ValueError", "dữ liệu hỏng")])])
    add_case("stream_status_error", cfg_v, [run_op(2)],
             attempts=[attempt(start_stream=[ok(4096)],
                               feed=[ok(5)],
                               stream_status=[err("DeviceLost", "mất màn")])])

    # -- man mat roi co lai / loi thiet lap / loi nhip --
    add_case("lost_mid_frames_recover", cfg_a, [run_op(12)],
             attempts=[attempt(show=[err("DeviceLost", "rút cáp")]), attempt()])
    add_case("lost_open_attempt", cfg_a, [run_op(12)],
             attempts=[attempt(open=err("DeviceLost", "rút cáp")), attempt()])
    add_case("setup_start_stream_busy", cfg_v, [run_op(3)],
             attempts=[attempt(start_stream=[err("DeviceBusy", "TURZX.exe đang giữ")])])
    add_case("setup_generic_error", cfg_a, [run_op(3)],
             attempts=[attempt(clear_overlay=[err("ValueError", "hỏng clear")])])
    add_case("setup_brightness_error", cfg_a, [run_op(3)],
             attempts=[attempt(brightness=[err("DeviceError", "lỗi sáng")])])
    add_case("tick_generic_error", cfg_a, [run_op(3)],
             attempts=[attempt(show=[err("ValueError", "hỏng vẽ")])])
    add_case("tick_locked_style_error", cfg_a, [run_op(2)],
             attempts=[attempt(show=[err("USBError", "lỗi USB")])])
    add_case("close_error_swallowed", cfg_a, [run_op(2), {"op": "close"}],
             attempts=[attempt(close=[err("DeviceLost", "close lỗi")])])

    # -- overlay / chunk truc tiep --
    add_case("overlay_periodic", cfg_v,
             [{"op": "open"}, {"op": "setup"},
              {"op": "stream_tick", "now": 0.0},
              {"op": "stream_tick", "now": 0.5},
              {"op": "stream_tick", "now": 1.0},
              {"op": "stream_tick", "now": 1.2}],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg)],
             attempts=[attempt(start_stream=[ok(4096)])])
    add_case("overlay_always_sent", cfg_v,
             [{"op": "open"}, {"op": "setup"},
              {"op": "send_overlay", "now": 0.0},
              {"op": "send_overlay", "now": 0.0},
              {"op": "send_overlay", "now": 1.0}],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg)],
             attempts=[attempt(start_stream=[ok(4096)])])
    add_case("next_chunk_direct", cfg_v,
             [{"op": "open"}, {"op": "setup"}, {"op": "next_chunk", "n": 7},
              {"op": "close"}],
             attempts=[attempt(start_stream=[ok(4096)])])
    add_case("next_chunk_default_size", cfg_vbig,
             [{"op": "open"}, {"op": "setup"}, {"op": "next_chunk", "n": 5},
              {"op": "close"}],
             attempts=[attempt(start_stream=[ok(0)])])
    add_case("data_now_cache", cfg_a,
             [{"op": "open"}, {"op": "data_now", "now": 0.0},
              {"op": "data_now", "now": 0.5}, {"op": "data_now", "now": 1.0},
              {"op": "data_now", "now": 1.5}, {"op": "data_now", "now": 2.0}],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg),
                   feed_entry(data3, reg=reg)])
    add_case("frames_tick_direct", cfg_a,
             [{"op": "open"}, {"op": "setup"},
              {"op": "frames_tick", "now": 0.0},
              {"op": "frames_tick", "now": 0.5},
              {"op": "frames_tick", "now": 1.0},
              {"op": "frames_tick", "now": 1.5}],
             feed=[feed_entry(data1, reg=reg), feed_entry(data2, reg=reg)])
    add_case("restart_op_then_run", cfg_a,
             [{"op": "run", "iters": 2}, {"op": "restart"}, {"op": "run", "iters": 2}])
    add_case("stop_op_disabled", cfg_off,
             [{"op": "run", "iters": 1}, {"op": "stop"}])
    add_case("different_clock_wall", cfg_a, [run_op(2)],
             feed=[feed_entry(data1, reg=reg)],
             mono=12.5, wall=1_766_000_123.456)


# ===========================================================================
# Ca sinh tu seed
# ===========================================================================
def build_random(rng: random.Random, count: int = 40):
    sources = ["cpu_temp", "gpu_temp", "ram_temp", "water_temp", "fps", "disk_temp"]
    for idx in range(count):
        layout_kind = rng.choice(["bar", "bar", "graph", "portrait", "video", "video_missing"])
        orient = "portrait" if layout_kind == "portrait" else "landscape"
        srcs = rng.sample(sources, rng.randint(1, 2))
        graphs = [s for s in sources if s not in srcs][:rng.randint(0, 1)] if layout_kind == "graph" else []
        if layout_kind == "video":
            video_name = rng.choice(["v_small.h264", "v_loop.h264", "v_big.h264"])
            layout = vlayout(f"Video {idx}", video_name)
        elif layout_kind == "video_missing":
            layout = layout_bar(
                f"Video thiếu {idx}", "landscape", srcs, (),
                bg={"type": "video", "value": video_rel("mat.h264"), "fit": "cover"},
            )
        else:
            layout = layout_bar(f"Bố cục {idx}", orient, srcs, graphs)
        alt_layout = layout_bar(f"Bố cục B {idx}", rng.choice(["landscape", "portrait"]),
                                list(reversed(srcs)), graphs)
        brightness = rng.choice([10, 35, 55, 80, 100])
        rotate = rng.choice([0, 90, 180, 270])
        fps = rng.choice([1, 2, 3, 5, 10])
        active = "a"
        cfg = make_cfg({"a": layout, "b": alt_layout}, active,
                       brightness=brightness, rotate=rotate, fps=fps)

        data_entries = []
        for _ in range(rng.randint(1, 3)):
            if rng.random() < 0.18:
                data_entries.append(feed_entry(err_msg=rng.choice(
                    ["hỏng cảm biến", "mất nguồn dữ liệu", "lỗi đọc nhanh"])))
            else:
                d = {s: round(rng.uniform(10.0, 90.0), 1) for s in sources if rng.random() < 0.7}
                data_entries.append(feed_entry(d, labels={s: f"Nhãn {s}" for s in d}))

        mutations = []
        changes = rng.randint(0, 2)
        used_at = set()
        for _ in range(changes):
            at = rng.randint(2, 5)
            if at in used_at:
                continue
            used_at.add(at)
            kind = rng.choice(["active", "rotate", "brightness", "fps", "off", "layout"])
            if kind == "active":
                mutations.append(mut(at, applied=make_cfg(
                    {"a": layout, "b": alt_layout}, "b", brightness=brightness,
                    rotate=rotate, fps=fps)))
            elif kind == "rotate":
                mutations.append(mut(at, applied=make_cfg(
                    {"a": layout, "b": alt_layout}, "a", brightness=brightness,
                    rotate=rng.choice([0, 90, 180, 270]), fps=fps)))
            elif kind == "brightness":
                mutations.append(mut(at, applied=make_cfg(
                    {"a": layout, "b": alt_layout}, "a",
                    brightness=rng.choice([0, 25, 60, 100]), rotate=rotate, fps=fps)))
            elif kind == "fps":
                mutations.append(mut(at, applied=make_cfg(
                    {"a": layout, "b": alt_layout}, "a", brightness=brightness,
                    rotate=rotate, fps=rng.choice([1, 4, 7, 10]))))
            elif kind == "off":
                mutations.append(mut(at, applied=make_cfg(
                    {"a": layout, "b": alt_layout}, "a", brightness=brightness,
                    rotate=rotate, fps=fps, enabled=False)))
            else:
                mutations.append(mut(at, applied=make_cfg(
                    {"a": alt_layout}, "a", brightness=brightness,
                    rotate=rotate, fps=fps)))

        # Kich ban man gia.
        direct = rng.random() < 0.3
        attempts = []
        open_fails = 0
        if direct:
            # Goi thang method: man phai mo duoc va khong loi giua chung (ban Python
            # khong bat loi ngoai `_run`).
            attempts.append(attempt(
                start_stream=[ok(rng.choice([0, 512, 4096, 65536, DEFAULT_CHUNK, -3]))],
            ))
        else:
            open_fails = rng.randint(0, 2)
            for _ in range(open_fails):
                attempts.append(attempt(open=err(rng.choice(
                    ["DeviceNotFound", "DeviceBusy", "DeviceLost", "ValueError", "USBError"]),
                    rng.choice(["màn chưa cắm", "TURZX.exe đang giữ", "màn bị rút", "lỗi lạ"]))))
        # Anh toi man: hong ngau nhien, stop giua hang doi.
        err_at = rng.randint(0, 4) if rng.random() < 0.25 else -1
        feed_script = []
        for k in range(rng.randint(0, 4)):
            if k == err_at:
                feed_script.append(err(rng.choice(
                    ["DeviceLost", "DeviceError", "ValueError", "USBError"]),
                    rng.choice(["rút cáp", "lỗi USB", "dữ liệu hỏng"])))
            else:
                r = ok(rng.choice([0, 0, 1, 2, 4, 5]))
                if rng.random() < 0.15:
                    r["stop"] = True
                feed_script.append(r)
        status_script = []
        for k in range(rng.randint(0, 4)):
            if k == err_at:
                status_script.append(err(rng.choice(
                    ["DeviceLost", "DeviceError", "ValueError"]), "mất màn"))
            else:
                r = ok(rng.choice([0, 1, 3, 4, 6]))
                if rng.random() < 0.15:
                    r["stop"] = True
                status_script.append(r)
        show_script = []
        if rng.random() < 0.18:
            show_script.append(err(rng.choice(
                ["ValueError", "DeviceLost", "DeviceError"]), "hỏng vẽ"))
        clear_script = []
        if rng.random() < 0.1:
            clear_script.append(err(rng.choice(["ValueError", "DeviceError"]), "hỏng xoá"))
        start_script = [ok(rng.choice([0, 512, 4096, 65536, DEFAULT_CHUNK, -3]))]
        if not direct:
            attempts.append(attempt(
                start_stream=start_script,
                feed=feed_script,
                stream_status=status_script,
                show=show_script,
                clear_overlay=clear_script,
                brightness=[],
            ))

        is_video = (layout_kind == "video")
        ops = []
        if direct:
            # Man mo duoc (attempt cuoi thanh cong), cac thao tac goi thang method.
            ops.append({"op": "open", "now": 0.0})
            ops.append({"op": "setup", "now": 0.0})
            ticks = rng.randint(1, 4)
            t = 0.0
            for _ in range(ticks):
                t += rng.choice([0.0, 0.25, 0.5, 1.0])
                if is_video:
                    ops.append({"op": "stream_tick", "now": t})
                else:
                    ops.append({"op": "frames_tick", "now": t})
                if rng.random() < 0.4:
                    ops.append({"op": "data_now", "now": t})
            if is_video and rng.random() < 0.5:
                ops.append({"op": "next_chunk", "n": rng.randint(1, 4)})
            if rng.random() < 0.3:
                ops.append({"op": "send_overlay", "now": t})
            if rng.random() < 0.5:
                ops.append({"op": "close"})
        else:
            iters = rng.randint(1, 6)
            if mutations:
                iters = max(iters, max(m["at"] for m in mutations) + 1)
            if open_fails:
                iters = max(iters, rng.randint(6, 12))
            ops.append(run_op(iters))
            if rng.random() < 0.2:
                ops.append({"op": "restart"})
            if rng.random() < 0.15:
                ops.append({"op": "stop"})

        add_case(
            f"rnd_{idx:03d}",
            cfg,
            ops,
            attempts=attempts,
            feed=data_entries,
            mutations=mutations,
            mono=round(rng.uniform(0.0, 20.0), 3),
            wall=STAMP + rng.choice([0.0, 123.456, 3600.0]),
        )


# ===========================================================================
# Sinh media gia (video H.264 gia lap, khong can giai ma)
# ===========================================================================
def make_media(seed: int):
    d = os.path.join(ROOT, MEDIA_ROOT, str(seed))
    os.makedirs(d, exist_ok=True)
    rng = random.Random(seed * 1_000_003 + 17)
    specs = {
        "v_small.h264": 800 + rng.randint(0, 500),
        "v_loop.h264": 9000 + rng.randint(0, 2000),
        "v_big.h264": DEFAULT_CHUNK * 2 + 500 + rng.randint(0, 5000),
    }
    for name, length in specs.items():
        r = random.Random(seed * 7919 + sum(ord(c) for c in name))
        data = r.randbytes(length)
        with open(os.path.join(d, name), "wb") as fh:
            fh.write(data)


def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    make_media(SEED)
    build_fixed()
    rng = random.Random(SEED)
    build_random(rng, 40)
    with open(args.out, "w", encoding="utf-8") as fh:
        for scen in SCENARIOS:
            out = run_scenario(scen)
            rec = {"fn": "turzx.runner", "args": [enc(scen)], "out": out}
            fh.write(json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(SCENARIOS)} case, seed={SEED}")


if __name__ == "__main__":
    main()
