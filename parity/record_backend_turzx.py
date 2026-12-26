#!/usr/bin/env python3
"""Ghi mau parity cho backend Rust: TURZX, chon tep, nhap cau hinh, cua so.

Cach goi: python3 parity/record_backend_turzx.py --seed N --out parity/backend_turzx.jsonl

- Goi ham Python that (`AstryxController.*`, `AstryxJsApi.win_*`) tren mot controller gia
  voi nguon so lieu gia (cam bien, GPU, o cua, psutil gia, quota gia, bo chon tep gia).
- Moi dong: {"fn", "args", "state", "out"} (hoac "err"/"err_msg" neu Python nem loi),
  them "saved" (cau hinh da luu) voi ham co goi `_save_cfg`.
- `state` mo ta controller: cfg, applied (tuy chon, mac dinh = cfg), now, mono, sensors,
  fps, gpu, storage, psutil, quota, fan_snap, picker, history_ticks.
- Anh PNG data URL duoc thay bang {"$png": {"w","h","mode","png"}}; file PNG that ghi
  vao rust/target/parity-backend-turzx/. Id bo cuc moi sinh ra duoc thay bang "$NEW_ID".
- Cung seed -> cung file tung byte (TZ UTC, gio/dong ho dong bang, psutil/quota/tep gia).
"""

from __future__ import annotations

import argparse
import base64
import copy
import io
import json
import math
import os
import random
import sys
import threading
import time
import types

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
os.environ["TZ"] = "UTC"
try:
    time.tzset()
except AttributeError:
    pass

from PIL import Image, ImageFont  # noqa: E402

# Ep layout_engine BASIC giong parity/record_turzx.py de chu khop ban Rust.
_ORIG_TRUETYPE = ImageFont.truetype


def _truetype_basic(*args, **kwargs):
    kwargs.setdefault("layout_engine", ImageFont.Layout.BASIC)
    return _ORIG_TRUETYPE(*args, **kwargs)


ImageFont.truetype = _truetype_basic

import astryx_api as API  # noqa: E402
import turzx_screen as TS  # noqa: E402

TS.get_font.cache_clear()

REAL_TIME = time.time
REAL_MONO = time.monotonic

PNG_DIR = "rust/target/parity-backend-turzx"
PNG_PREFIX = "data:image/png;base64,"
NOW = 1_766_000_000.0
MONO = 1_000.0

VIRTUAL_FPS = "[Tổng hợp] FPS (game đang chạy)"
VIRTUAL_CPU = "[Tổng hợp] CPU Package (Tctl/Tdie)"
VIRTUAL_RAM = "[Tổng hợp] RAM nóng nhất (SPD Hub)"
VIRTUAL_WATER = "[Tổng hợp] Nhiệt nước làm mát"


# ------------------------------------------------------------------ psutil gia --
class _FakePsutil(types.ModuleType):
    def __init__(self):
        super().__init__("psutil")
        self.data = None

    def _d(self):
        if not self.data:
            raise RuntimeError("khong co psutil")
        return self.data

    def virtual_memory(self):
        vm = self._d().get("vm")
        if vm is None:
            raise RuntimeError("khong co vm")
        return types.SimpleNamespace(**vm)

    def net_io_counters(self):
        net = self._d().get("net")
        if net is None:
            return None
        return types.SimpleNamespace(**net)

    def disk_io_counters(self):
        disk = self._d().get("disk")
        if disk is None:
            return None
        return types.SimpleNamespace(**disk)


FAKE_PSUTIL = _FakePsutil()
sys.modules["psutil"] = FAKE_PSUTIL


# ------------------------------------------------------------------ quota gia --
QUOTA_MAP: dict[str, object] = {}


def _fake_quota_load(path=None, now=None):
    key = os.fspath(path) if path else ""
    if key not in QUOTA_MAP:
        return None
    return copy.deepcopy(QUOTA_MAP[key])


TS.quota.load = _fake_quota_load


# ------------------------------------------------------------- controller gia --
class _HubReader:
    def __init__(self, sensors, fps):
        self.sensors = sensors
        self.fps = fps

    def read(self):
        d = copy.deepcopy(self.sensors)
        d[VIRTUAL_FPS] = [self.fps, ""]
        return d


class _SsdReader:
    def __init__(self, snap):
        self.snap = snap

    def read_storage_once(self):
        pass

    def storage_snapshot(self, with_hist=False):
        return copy.deepcopy(self.snap)


def derive_mb_draft(cfg):
    """Giong `initial_mb_draft` cua backend Rust."""
    if not isinstance(cfg, dict):
        return {
            "mode": 4,
            "mode_index": 0,
            "theme": 0,
            "image_path": "",
            "image_fit": "cover",
            "image_rotate": 0,
        }
    mode = int(cfg.get("mode", 4))
    mode_index = int(cfg.get("mode_index", 0))
    live = cfg.get("live")
    if not isinstance(live, dict):
        live = {}
    try:
        theme = int(live.get("theme", 0))
    except (TypeError, ValueError):
        theme = 0
    image = cfg.get("image")
    if not isinstance(image, dict):
        image = {}
    path = image.get("path")
    path = path if isinstance(path, str) else ""
    fit = image.get("fit")
    fit = fit if isinstance(fit, str) else "cover"
    try:
        rotate = int(image.get("rotate", 0))
    except (TypeError, ValueError):
        rotate = 0
    return {
        "mode": mode,
        "mode_index": mode_index,
        "theme": theme,
        "image_path": path,
        "image_fit": fit,
        "image_rotate": rotate,
    }


class _FakeCtrl:
    def __init__(self, st):
        self.state = st
        self._lock = threading.RLock()
        self.cfg = copy.deepcopy(st.get("cfg", {}))
        self.applied = (
            copy.deepcopy(st["applied"]) if "applied" in st else copy.deepcopy(self.cfg)
        )
        self._mb_draft = derive_mb_draft(self.cfg)
        self._vga_draft_override = None
        self._turzx_feed = None
        self._gpu_sample = copy.deepcopy(st.get("gpu", {}))
        self._fan_snap = copy.deepcopy(st.get("fan_snap", []))
        self._cpu_temp = None
        self._cpu_clock = None
        self._storage = copy.deepcopy(st.get("storage", {"drives": []}))
        self.window = None
        self.on_hide_cb = lambda *a, **k: None
        self.on_quit_cb = lambda *a, **k: None
        self.turzx_runner = types.SimpleNamespace(history=TS.History())
        self.saved_calls = 0
        self.saved = None
        self.logs = []
        self._quitting = False
        self._hidden = False
        self._identify_lock = threading.Lock()

    def _log(self, msg):
        self.logs.append(str(msg))

    def _save_cfg(self):
        self.saved_calls += 1
        try:
            self.saved = copy.deepcopy(API.AstryxController._persisted_cfg(self))
        except Exception:
            self.saved = None

    def _get_hub(self):
        return _HubReader(self.state.get("sensors", {}), self.state.get("fps"))

    def _ssd_reader(self):
        return _SsdReader(self._storage)

    def pick_file(self, title, file_types=()):
        return copy.deepcopy(self.state.get("picker"))

    def _ensure_gpu(self):
        raise RuntimeError("legacy")

    def _get_turzx_feed(self):
        if self._turzx_feed is None:
            self._turzx_feed = TS.DataFeed(self)
        return self._turzx_feed

    def _gpu_legacy_error(self, what="điều khiển màn/LED card AORUS"):
        return {
            "ok": False,
            "error": f'Đã bỏ {what} trên máy này; dùng tab màn TURZX 5.2".',
        }


# ------------------------------------------------------------- helpers JSON --
def clean(v):
    if v is None or isinstance(v, (bool, str)):
        return v
    if isinstance(v, int):
        return v
    if isinstance(v, float):
        if not math.isfinite(v):
            raise ValueError("so khong huu han: %r" % (v,))
        return v
    if isinstance(v, (list, tuple)):
        return [clean(x) for x in v]
    if isinstance(v, dict):
        return {str(k): clean(x) for k, x in v.items()}
    raise TypeError("khong ma hoa duoc %r" % (type(v),))


def replace_id(v, old, new):
    if isinstance(v, str):
        return new if v == old else v
    if isinstance(v, list):
        return [replace_id(x, old, new) for x in v]
    if isinstance(v, dict):
        return {
            (new if isinstance(k, str) and k == old else k): replace_id(x, old, new)
            for k, x in v.items()
        }
    return v


def _write_png_ref(url, line_no, counter):
    raw = base64.b64decode(url[len(PNG_PREFIX):])
    im = Image.open(io.BytesIO(raw))
    im.load()
    os.makedirs(PNG_DIR, exist_ok=True)
    rel = f"{PNG_DIR}/img_{line_no:04d}_{counter}.png"
    with open(rel, "wb") as f:
        f.write(raw)
    return {
        "$png": {
            "w": int(im.width),
            "h": int(im.height),
            "mode": str(im.mode),
            "png": rel,
        }
    }


def canon_png(v, line_no, counter):
    if isinstance(v, str) and v.startswith(PNG_PREFIX):
        desc = _write_png_ref(v, line_no, counter[0])
        counter[0] += 1
        return desc
    if isinstance(v, list):
        return [canon_png(x, line_no, counter) for x in v]
    if isinstance(v, dict):
        return {k: canon_png(x, line_no, counter) for k, x in v.items()}
    return v


# ---------------------------------------------------------- lich su do thi --
def setup_history(ctrl, st):
    ticks = int(st.get("history_ticks", 0) or 0)
    if ticks <= 0:
        return
    for _ in range(ticks):
        applied = ctrl.applied if isinstance(ctrl.applied, dict) else {}
        cfg = ctrl.cfg if isinstance(ctrl.cfg, dict) else {}
        at = applied.get("turzx")
        if isinstance(at, dict):
            section = at
        else:
            ct = cfg.get("turzx")
            section = ct if isinstance(ct, dict) else {}
        filled = TS.fill_cfg({"turzx": copy.deepcopy(section)})
        if not bool(filled.get("enabled", True)):
            continue
        feed = ctrl._turzx_feed
        if feed is None:
            feed = TS.DataFeed(ctrl)
            ctrl._turzx_feed = feed
        data, _reg = feed.build()
        layouts = filled.get("layouts") or {}
        active = str(filled.get("active") or "")
        layout = layouts.get(active) if isinstance(layouts, dict) else None
        if layout is None:
            layout = next(iter(layouts.values()), TS._blank_layout())
        ctrl.turzx_runner.history.extend(data, TS.graph_sources(layout))


# ------------------------------------------------------------ ghi mot ca --
WINDOW_FNS = {"win_begin_drag", "win_close", "hide_to_tray", "quit_app"}
ID_FNS = {"turzx_add_layout", "turzx_duplicate_layout"}


class Recorder:
    def __init__(self, out_path, seed):
        self.out_path = out_path
        self.seed = seed
        self.counts: dict[str, int] = {}
        self.lines = 0
        self.fh = open(out_path, "w", encoding="utf-8")
        os.makedirs(PNG_DIR, exist_ok=True)

    def close(self):
        self.fh.close()

    def add(self, fn, args, state, *, saved=False, err_msg=False):
        state = clean(copy.deepcopy(state))
        args = clean(args)
        self.lines += 1
        line_no = self.lines
        now = float(state.get("now", NOW))
        mono = float(state.get("mono", MONO))
        FAKE_PSUTIL.data = copy.deepcopy(state.get("psutil"))
        QUOTA_MAP.clear()
        QUOTA_MAP.update(copy.deepcopy(state.get("quota", {}) or {}))
        ctrl = _FakeCtrl(state)
        entry: dict = {"fn": fn, "args": args, "state": state}
        time.time = lambda: now
        time.monotonic = lambda: mono
        try:
            setup_history(ctrl, state)
            if fn in WINDOW_FNS:
                api = API.AstryxJsApi(ctrl)
                out = getattr(api, fn)(*copy.deepcopy(args))
            else:
                method = getattr(API.AstryxController, fn)
                out = method(ctrl, *copy.deepcopy(args))
            val = clean(out)
            new_id = None
            if (
                fn in ID_FNS
                and isinstance(val, dict)
                and val.get("ok")
                and isinstance(val.get("id"), str)
            ):
                new_id = val["id"]
                val = replace_id(val, new_id, "$NEW_ID")
            entry["out"] = canon_png(val, line_no, [0])
        except Exception as exc:  # noqa: BLE001 - ghi dung ten lop loi
            entry["err"] = type(exc).__name__
            if err_msg:
                entry["err_msg"] = str(exc)
        finally:
            time.time = REAL_TIME
            time.monotonic = REAL_MONO
        if saved:
            sv = None
            if ctrl.saved_calls > 0 and ctrl.saved is not None:
                sv = clean(ctrl.saved)
                if new_id is not None:
                    sv = replace_id(sv, new_id, "$NEW_ID")
            entry["saved"] = sv
        line = json.dumps(entry, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        self.fh.write(line + "\n")
        self.fh.flush()
        self.counts[fn] = self.counts.get(fn, 0) + 1


# ------------------------------------------------------------- du lieu mau --
def _sensor_set_full():
    return {
        VIRTUAL_CPU: [62.4, "°C"],
        "[Tự đọc] CPU / Load": [37.0, "%"],
        "[Tự đọc] CPU / Package Power": [88.5, "W"],
        "[Tự đọc] CPU / Clock": [4520.0, "MHz"],
        "[Tự đọc] CPU / Clock Max": [5250.0, "MHz"],
        "[Tự đọc] RAM / Temp 1": [45.5, "°C"],
        "[Tự đọc] RAM / Temp 2": [47.0, "°C"],
        "[Cơ bản] RAM / Load": [63.0, "%"],
        "[Cơ bản] RAM / Used": [20.4, "GB"],
        VIRTUAL_WATER: [34.2, "°C"],
        "[D5 NEXT] Nhiệt độ nước": [35.1, "°C"],
        "[D5 NEXT] Tốc độ bơm": [3020.0, "RPM"],
        "[D5 NEXT] Mức bơm": [55.0, "%"],
        "[D5 NEXT] Công suất bơm": [12.4, "W"],
        "[D5 NEXT] Lưu lượng": [121.0, "l/h"],
        "[LEAKSHIELD] Áp suất": [-1.7, "mbar"],
        "[LEAKSHIELD] Nhiệt độ 1": [31.0, "°C"],
        "[LEAKSHIELD] Lưu lượng": [119.0, "l/h"],
        "[LEAKSHIELD] Tốc độ bơm": [2800.0, "RPM"],
        "[Tự đọc] SSD / Samsung 990": [42.0, "°C"],
        "[Tự đọc] SSD / WD SN850X": [39.0, "°C"],
        "[Tự đọc] W_PUMP+": [3150.0, "RPM"],
    }


def _sensor_set_hwinfo():
    return {
        VIRTUAL_CPU: [55.0, "°C"],
        "[HWiNFO] CPU / Load": [21.0, "%"],
        "[HWiNFO] CPU / Package Power": [64.0, "W"],
        "[HWiNFO] CPU / Clock": [4100.0, "MHz"],
        "[HWiNFO] CPU / Clock Max": [5050.0, "MHz"],
        "[HWiNFO] DIMM / SPD Hub 1": [41.0, "°C"],
        "[HWiNFO] DIMM / SPD Hub 2": [42.5, "°C"],
        "[HWiNFO] RAM / Physical Memory Load": [58.0, "%"],
        "[HWiNFO] RAM / Physical Memory Used": [18432.0, "MB"],
        "[HWiNFO] T_Sensor / Water Temperature": [33.5, "°C"],
        "[HWiNFO] S.M.A.R.T.: Samsung 990 / Drive Temperature": [41.0, "°C"],
    }


def _gpu(temp=64.0, use=73.0, pw=210.0, clk=2610.0, mclk=14001.0, mu=47.0, fan=1200.0):
    return {
        "temp": temp,
        "use": use,
        "pw": pw,
        "clk": clk,
        "mclk": mclk,
        "mu": mu,
        "fan": fan,
    }


def _storage(drives=None):
    if drives is None:
        drives = [
            {"name": "Samsung 990 PRO", "temp": 42.0},
            {"name": "WD SN850X", "temp": 39.0},
        ]
    return {"drives": drives, "age": 1.0, "on": True}


def _psutil(vm=True, net=True, disk=True):
    if not vm and not net and not disk:
        return None
    d = {}
    if vm:
        d["vm"] = {"total": 34359738368, "available": 17179869184, "percent": 50.0}
    else:
        d["vm"] = None
    if net:
        d["net"] = {"bytes_recv": 123456789, "bytes_sent": 23456789}
    else:
        d["net"] = None
    if disk:
        d["disk"] = {"read_bytes": 456789012, "write_bytes": 123456789}
    else:
        d["disk"] = None
    return d


def _quota_block():
    return {
        "stale": False,
        "pools": [
            {
                "id": "claude",
                "name": "Claude",
                "buckets": [
                    {"label": "5h", "left": 42.0},
                    {"label": "tuần", "left": 65.0},
                ],
            },
            {
                "id": "chatgpt",
                "name": "GPT Plus",
                "buckets": [
                    {"label": "5h", "left": 84.0},
                    {"label": "tuần", "left": 46.0},
                ],
            },
            {
                "id": "chatgptbiz",
                "name": "GPT Biz",
                "buckets": [
                    {"label": "5h", "left": 16.0},
                    {"label": "tuần", "left": 76.0},
                ],
            },
            {
                "id": "gemini",
                "name": "Gemini",
                "buckets": [
                    {"label": "5h", "left": 27.0},
                    {"label": "tuần", "left": 58.0},
                ],
            },
            {
                "id": "opencode",
                "name": "DeepSeek",
                "buckets": [
                    {"label": "5h", "left": 81.0},
                    {"label": "tuần", "left": 33.0},
                    {"label": "tháng", "left": 70.0},
                ],
            },
        ],
    }


def base_state(cfg, **kw):
    st = {"cfg": cfg, "now": NOW, "mono": MONO}
    st.update(kw)
    return st


# ------------------------------------------------------------- turzx helpers --
def _w(wid, wtype, x, y, w, h, props=None, z=1):
    return {
        "id": wid,
        "type": wtype,
        "x": x,
        "y": y,
        "w": w,
        "h": h,
        "z": z,
        "props": props or {},
    }


def _layout(name="Bố cục thử", orient="landscape", widgets=None, **extra):
    lay = {
        "name": name,
        "orient": orient,
        "background": {"type": "color", "value": "#101820", "fit": "cover"},
        "widgets": list(widgets or []),
    }
    lay.update(extra)
    return lay


def _small_layouts():
    w1 = [
        _w("t1", "text", 24, 20, 420, 46, {"text": "Nhiệt CPU", "size": 28, "font": "ChakraPetch-Bold"}),
        _w("v1", "value", 24, 72, 300, 100, {"source": "cpu_temp", "label": "CPU", "decimals": 1, "size": 52}),
        _w("g1", "gauge", 360, 20, 200, 200, {"source": "cpu_load", "label": "Tải", "min": 0, "max": 100}),
        _w("b1", "bar", 24, 190, 300, 52, {"source": "ram_load", "label": "RAM"}),
        _w("c1", "clock", 24, 260, 300, 60, {"format": "%H:%M:%S", "size": 40}),
        _w("r1", "rect", 340, 230, 280, 110, {"fill": "#1c2330", "alpha": 200, "radius": 12}, z=0),
        _w("t2", "text", 356, 252, 240, 40, {"text": "Astryx TURZX 5.2", "size": 24, "color": "#00e5ff"}),
    ]
    w2 = [
        _w("p1", "value", 40, 80, 400, 150, {"source": "gpu_temp", "label": "GPU", "decimals": 1, "size": 72}),
        _w("gr1", "graph", 40, 300, 620, 240, {"source": "cpu_temp", "label": "CPU 60s", "seconds": 60}),
        _w("clk", "clock", 40, 600, 620, 120, {"format": "%d/%m/%Y %H:%M", "size": 54}),
        _w("bar1", "bar", 40, 760, 620, 70, {"source": "cpu_load", "label": "Tải CPU"}),
    ]
    return {
        "l1": _layout("Bố cục 1", "landscape", w1),
        "l2": _layout("Bố cục dọc", "portrait", w2),
    }


def _turzx_cfg(layouts=None, active="l1", **extra):
    t = {
        "enabled": True,
        "brightness": 80,
        "rotate": 0,
        "fps": 4,
        "quota_state": "",
        "active": active,
        "layouts": copy.deepcopy(layouts if layouts is not None else _small_layouts()),
    }
    t.update(extra)
    return {"turzx": t}


def _feed_state(cfg, **extra):
    st = {
        "cfg": cfg,
        "sensors": _sensor_set_full(),
        "fps": 144.0,
        "gpu": _gpu(),
        "storage": _storage(),
        "psutil": _psutil(),
        "quota": {"": _quota_block()},
        "fan_snap": [
            {"idx": 0, "hw_name": "CPU_FAN", "rpm": 1180.0, "pwm": 45.0},
            {"idx": 4, "hw_name": "W_PUMP+", "rpm": 3150.0, "pwm": 65.0},
        ],
        "history_ticks": 0,
    }
    st.update(extra)
    if "applied" not in st:
        st["applied"] = {
            "mb_fan": {
                "channels": {
                    "0": {"label": "Quạt CPU", "spot": "cpu_fan"},
                    "4": {"label": "Bơm nước", "spot": "w_pump1", "pump": True},
                }
            }
        }
    return st


# ------------------------------------------------------------------- main ----
def build(seed, out_path):
    rng = random.Random(seed)
    rec = Recorder(out_path, seed)

    # ---- 1) turzx_save
    lay = _small_layouts()
    lay2 = copy.deepcopy(lay)
    lay2["l1"]["template"] = "toigian"
    lay2["l1"]["rev"] = 2
    lay2["l1"]["edited"] = True
    for i in range(3):
        cfg = _turzx_cfg(lay)
        patch = {
            "enabled": bool(i % 2),
            "brightness": rng.randint(0, 100),
            "rotate": rng.choice([0, 90, 180, 270]),
            "fps": rng.randint(1, 10),
            "active": "l2",
        }
        if i == 1:
            patch["quota_state"] = "D:/quota-tray/MAY/state.json"
        rec.add("turzx_save", [patch], base_state(cfg))
    rec.add(
        "turzx_save",
        [{"layouts": {"l1": {"name": "Đã sửa", "widgets": [_w("x", "text", 10, 10, 200, 40, {"text": "Mới"})]}}}],
        base_state(_turzx_cfg(lay)),
    )
    rec.add(
        "turzx_save",
        [{"layouts": {"l1": {"name": "Giữ mẫu", "widgets": []}}}],
        base_state(_turzx_cfg(lay2)),
    )
    rec.add(
        "turzx_save",
        [
            {
                "layouts": {
                    "l3": _layout("Bố cục mới", "portrait", [_w("v", "value", 10, 10, 200, 80, {"source": "gpu_temp"})]),
                    "l2": "khong-phai-dict",
                }
            }
        ],
        base_state(_turzx_cfg(lay)),
    )
    for bad in ([1, 2], "chuoi", 7, None):
        rec.add("turzx_save", [bad], base_state(_turzx_cfg(lay, brightness=33)))
    rec.add("turzx_save", [{"brightness": 30}], base_state({"turzx": {}}))
    rec.add(
        "turzx_save",
        [{"enabled": False, "active": "goc"}],
        base_state(
            _turzx_cfg(lay),
            applied={"turzx": _turzx_cfg(lay)["turzx"]},
        ),
        saved=True,
    )
    rec.add(
        "turzx_save",
        [{"brightness": 44}],
        base_state(_turzx_cfg(lay), applied={"mode": 4}),
        saved=True,
    )

    # ---- 2) turzx_add_layout / delete / duplicate
    for tid, nm in [
        ("toigian", None),
        ("doc_toigian", "Của tôi"),
        (None, "Bố cục mới"),
        (None, None),
        ("toigian", "Tên riêng"),
    ]:
        rec.add(
            "turzx_add_layout",
            [tid, nm],
            base_state(_turzx_cfg(lay)),
            saved=True,
        )
    rec.add(
        "turzx_add_layout",
        ["khong_co", None],
        base_state(_turzx_cfg(lay)),
    )
    rec.add(
        "turzx_add_layout",
        [123, None],
        base_state(_turzx_cfg(lay)),
    )
    rec.add(
        "turzx_add_layout",
        [None, "Không lưu applied"],
        base_state(_turzx_cfg(lay), applied={"mode": 4}),
        saved=True,
    )
    for lid in ["l2", "l1", "l9", 123, None]:
        cfg = _turzx_cfg(lay)
        if lid != "l1":
            cfg["turzx"]["active"] = "l1"
        rec.add("turzx_delete_layout", [lid], base_state(cfg), saved=True)
    only = {"solo": _layout("Chỉ một", "landscape", [])}
    rec.add(
        "turzx_delete_layout",
        ["solo"],
        base_state(_turzx_cfg(only, active="solo")),
        saved=True,
    )
    unnamed = _small_layouts()
    unnamed["l2"].pop("name", None)
    for lid in ["l1", "l2", "l9"]:
        rec.add(
            "turzx_duplicate_layout",
            [lid],
            base_state(_turzx_cfg(unnamed, active="l2")),
            saved=True,
        )
    rec.add(
        "turzx_duplicate_layout",
        ["l2"],
        base_state(_turzx_cfg(unnamed, active="l2"), applied={"mode": 4}),
        saved=True,
    )

    # ---- 3) turzx_preview
    rec.add(
        "turzx_preview",
        [None],
        _feed_state(_turzx_cfg(lay)),
    )
    lay_port = _small_layouts()
    rec.add(
        "turzx_preview",
        [None],
        _feed_state(_turzx_cfg(lay_port, active="l2"), history_ticks=3, sensors=_sensor_set_full()),
    )
    rec.add(
        "turzx_preview",
        ["l2"],
        _feed_state(_turzx_cfg(lay), history_ticks=0, sensors=_sensor_set_hwinfo(), quota={}),
    )
    rec.add(
        "turzx_preview",
        ["khong_ton_tai"],
        _feed_state(_turzx_cfg(lay)),
    )
    rec.add(
        "turzx_preview",
        [7],
        _feed_state(_turzx_cfg(lay)),
    )
    rec.add(
        "turzx_preview",
        [None],
        _feed_state({"turzx": "hỏng"}, sensors={}, gpu={}, storage={"drives": []}, psutil=None, quota={}),
    )
    rec.add(
        "turzx_preview",
        [None],
        _feed_state(
            _turzx_cfg(lay),
            sensors={},
            gpu={},
            storage={"drives": []},
            psutil=None,
            quota={},
            fps=None,
        ),
    )
    # layout co widget loi + background anh khong ton tai
    bad_lay = {
        "bad": {
            "name": "Lỗi widget",
            "orient": "landscape",
            "background": {"type": "image", "value": "khong/co/anh.png", "fit": "cover"},
            "widgets": [
                {"id": "a", "type": "text", "x": "abc", "y": 0, "w": 10, "h": 10, "props": {}},
                {"id": "b", "type": "khong_co", "x": 0, "y": 0, "w": 10, "h": 10, "props": {}},
                _w("ok", "value", 20, 20, 260, 90, {"source": "water_temp", "label": "Nước"}),
            ],
        }
    }
    rec.add(
        "turzx_preview",
        [None],
        _feed_state(_turzx_cfg(bad_lay, active="bad")),
    )

    # ---- 4) turzx_sources / widget types / templates
    rec.add("turzx_sources", [], _feed_state(_turzx_cfg(lay)))
    rec.add(
        "turzx_sources",
        [],
        _feed_state(
            _turzx_cfg(lay),
            sensors={},
            gpu={},
            storage={"drives": []},
            psutil=None,
            quota={},
            fps=None,
            fan_snap=[],
        ),
    )
    rec.add(
        "turzx_sources",
        [],
        _feed_state(
            _turzx_cfg(lay),
            sensors=_sensor_set_hwinfo(),
            gpu=_gpu(51.0, 12.0, 70.0, 2520.0, 14001.0, 25.0, 900.0),
            storage={"drives": [{"name": "Ổ C", "temp": 38.0}]},
            quota={"": _quota_block()},
        ),
    )
    cfg_q = _turzx_cfg(lay, quota_state="D:/quota-tray/PC-1/state.json")
    rec.add(
        "turzx_sources",
        [],
        _feed_state(cfg_q, quota={"D:/quota-tray/PC-1/state.json": _quota_block()}),
    )
    rec.add(
        "turzx_sources",
        [],
        _feed_state(cfg_q, quota={}),
    )
    rec.add(
        "turzx_sources",
        [],
        _feed_state(
            _turzx_cfg(lay),
            psutil=_psutil(vm=True, net=False, disk=False),
            sensors={VIRTUAL_CPU: [50.0, "°C"]},
            storage={"drives": []},
            quota={},
        ),
    )
    rec.add(
        "turzx_sources",
        [],
        _feed_state(_turzx_cfg({"bad": "x"}), sensors={}, quota={}),
    )
    rec.add("turzx_widget_types", [], base_state(_turzx_cfg(lay)))
    rec.add(
        "turzx_templates",
        [],
        _feed_state(_turzx_cfg(lay, active="l2"), history_ticks=2),
    )

    # ---- 5) pickers
    rec.add(
        "mb_lcd_pick_image",
        [],
        base_state(
            {"mode": 4, "image": {"path": "", "fit": "cover", "rotate": 0}},
            picker="assets/board_glacial.png",
        ),
        saved=True,
    )
    rec.add(
        "mb_lcd_pick_image",
        [],
        base_state({"mode": 4, "image": {"path": "old.png", "fit": "cover", "rotate": 0}}, picker=None),
    )
    rec.add(
        "mb_lcd_pick_image",
        [],
        base_state({"mode": 4, "image": {"path": "", "fit": "cover", "rotate": 0}}, picker="thu_muc/anh dep.png"),
        saved=True,
    )
    for kind in ["image", "gif", "video", " Image ", "KHONG", None, "VIDEO"]:
        cfg = _turzx_cfg(lay)
        st = base_state(cfg, picker="D:/Anh/nền đẹp.png" if kind else None)
        rec.add("turzx_pick_file", [kind], st)
    for kind in ["gif", "image", "khac", None]:
        cfg = {"gpu": {}, "mode": 4}
        rec.add(
            "vga_lcd_pick_file",
            [kind],
            base_state(cfg, picker="C:/Anh/nen.gif" if kind == "gif" else "C:/Anh/nen.png"),
            saved=True,
        )
    rec.add(
        "vga_lcd_pick_file",
        ["image"],
        base_state({"gpu": {}, "mode": 4}, picker=None),
    )

    # ---- 6) mb_lcd_set_draft
    cfg_draft = {
        "mode": 4,
        "mode_index": 0,
        "live": {"theme": 1},
        "image": {"path": "", "fit": "cover", "rotate": 0},
    }
    rec.add("mb_lcd_set_draft", [{"mode": 2, "mode_index": 3}], base_state(cfg_draft))
    rec.add("mb_lcd_set_draft", [{"image_path": "a.png", "moi": 1}], base_state(cfg_draft))
    for bad in ([1], "abc", None):
        rec.add("mb_lcd_set_draft", [bad], base_state(cfg_draft))

    # ---- 7) vga_lcd_save / vga_led_save / vga_led_all_off
    for patch in [
        {"lcd_mode": 3, "fit": "contain", "brightness_tmp": 1},
        {"override": "image"},
        [],
        None,
        5,
        "khong_override",
    ]:
        rec.add(
            "vga_lcd_save",
            [patch],
            base_state({"gpu": {}, "mode": 4}),
            saved=True,
        )
    rec.add("vga_lcd_save", ["co override day"], base_state({"gpu": {}}), err_msg=True)
    rec.add(
        "vga_led_save",
        [{"rgb_mode": "Wave", "temp_led": {"enabled": False, "t_low": 35.0}}],
        base_state({"gpu": {"temp_led": {"t_low": 30.0}}}),
        saved=True,
    )
    rec.add(
        "vga_led_save",
        [{"rgb_brightness": 7, "khac": [1, 2]}],
        base_state({"mode": 4}),
        saved=True,
    )
    rec.add("vga_led_save", [None], base_state({"gpu": {}}), saved=True)
    rec.add("vga_led_save", [{"temp_led": {}}], base_state({"gpu": {"temp_led": {"enabled": True}}}), saved=True)
    rec.add("vga_led_all_off", [], base_state({"gpu": {"rgb_zones": []}}))
    rec.add("vga_led_all_off", [], base_state({"mode": 4}))
    rec.add("vga_led_all_off", [], base_state({"gpu": "hỏng"}))

    # ---- 8) cac ham legacy VGA chi tra loi
    legacy = [
        ("vga_lcd_set_mode", [3]),
        ("vga_lcd_set_mode", [None]),
        ("vga_lcd_power", [True]),
        ("vga_lcd_power", [0]),
        ("vga_lcd_apply_dash", [3, 5]),
        ("vga_lcd_set_feed", [True]),
        ("vga_lcd_apply_carousel", [[1, 2], 4]),
        ("vga_lcd_upload", ["image", {"path": "a.png"}]),
        ("vga_lcd_save_flash", []),
        ("vga_lcd_recover", []),
        ("vga_led_apply", []),
        ("vga_led_identify", [2]),
    ]
    for fn, args in legacy:
        rec.add(fn, args, base_state({"gpu": {}, "mode": 4}))

    # ---- 9) LED
    for preset in ["rog_strix", "rog_strix_static", "rog_glacial", "rog_glacial_breath", "rog_astral", "water_temp", "khong_co", None]:
        cfg = {"mb_led": {"ports": {"argb_1": {"label": "Dải 1", "plug": "argb", "ch": 4}}}, "ram_led": {}}
        rec.add(
            "led_apply_preset",
            [preset],
            base_state(cfg, applied={"mb_led": {}, "ram_led": {}}),
            saved=True,
        )
    for patch in [
        {"all": {"mode": "Static", "color": "#00ff00"}},
        {"temp": {"t_low": 30.0, "t_high": 75.0}},
        {"ports": {"argb_1": {"plug": "argb", "ch": 3}, "khong_co": {"plug": "argb"}}},
        {"sel": "argb_1", "sync": True},
        {"all": {"mode": "Breathing"}, "x": 1},
        None,
        [1],
    ]:
        cfg = {"mb_led": {}, "ram_led": {}}
        rec.add(
            "mb_led_save",
            [patch],
            base_state(cfg, applied={"mb_led": {"sel": "argb_1"}, "ram_led": {}}),
            saved=True,
        )
    for patch in [
        {"enabled": True, "effect": "Breathing", "color": "#00ff00", "brightness": 80, "speed": 3},
        {"effect": "Static", "khac": 1},
        None,
        {"sync_mb": False},
    ]:
        cfg = {"ram_led": {}, "mb_led": {}}
        rec.add(
            "ram_led_save",
            [patch],
            base_state(cfg, applied={"ram_led": {}}),
            saved=True,
        )

    # ---- 10) fan
    for key, cid in [
        ("quiet", None),
        ("balanced", "0"),
        ("perf", "2"),
        ("bios", "1"),
        ("quiet", 3),
        ("khong_co", None),
        (None, None),
        (5, None),
    ]:
        cfg = {
            "mb_fan": {
                "channels": {
                    "1": {"pump": True, "min_pct": 40, "mode": "fixed", "fixed": 70},
                    "2": {"pump": False, "mode": "fixed", "fixed": 50},
                }
            }
        }
        rec.add("mb_fan_apply_preset", [key, cid], base_state(cfg, applied={"mb_fan": {}}))
    for i in range(2):
        cfg = {"mb_fan": {"preset": "quiet", "channels": {"0": {"mode": "curve", "points": [[30, 50], [60, 80]]}}}}
        if i == 1:
            cfg["mb_fan"] = {}
        rec.add("mb_fan_restore_all", [], base_state(cfg, applied={"mb_fan": {}}))

    # ---- 11) cua so
    for fn, args, close_tray in [
        ("win_begin_drag", [], True),
        ("win_close", [], True),
        ("win_close", [], False),
        ("hide_to_tray", [], True),
        ("quit_app", [], False),
    ]:
        cfg = {"close_to_tray": close_tray, "ui_theme": "dark"}
        rec.add(fn, args, base_state(cfg))
    rec.close()
    return rec.lines, rec.counts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", default="parity/backend_turzx.jsonl")
    ns = ap.parse_args()
    lines, counts = build(ns.seed, ns.out)
    sys.stderr.write(f"da ghi {lines} ca vao {ns.out}\n")
    for k in sorted(counts):
        sys.stderr.write(f"  {k}: {counts[k]}\n")


if __name__ == "__main__":
    main()
