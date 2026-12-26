#!/usr/bin/env python3
"""Ghi hanh vi noi LED main, LED RAM va quat/bom vao app (parity task 54).

Chay that `AstryxJsApi` / `AstryxController` cua ban Python voi thiet bi gia:
- Aura main: HID gia (nhu record_dev_aura) + dong ho gia.
- Quat/bom: FanController/FanRunner gia ghi lai lenh ra phan cung.
- LED RAM: EneDram gia ghi lai lenh ra phan cung.

`--seed N --out <file>`: cung seed ra cung noi dung, khac seed khac ca.
"""
from __future__ import annotations

import argparse
import copy
import json
import os
import random
import shutil
import sys
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)
if os.path.join(ROOT, "parity") not in sys.path:
    sys.path.insert(0, os.path.join(ROOT, "parity"))

os.environ["TZ"] = "UTC0"
try:
    time.tzset()
except AttributeError:
    pass

import astryx_api as API  # noqa: E402
import aura_mb  # noqa: E402
import ene_dram  # noqa: E402
import fan_mb  # noqa: E402
import record_dev_api as R1  # noqa: E402
import record_dev_aura as RDA  # noqa: E402

SEED = 1
NOW = 1_766_000_000.0
BASE_DIR = "rust/target/parity-dev-api2"

enc = R1.enc


class SyncThread:
    """Thread dong bo: job chay ngay trong start(), dung cho parity tin cay."""

    def __init__(self, target=None, args=(), kwargs=None, daemon=None, name=None):
        self.target = target
        self.args = tuple(args or ())
        self.kwargs = dict(kwargs or {})
        self.daemon = bool(daemon)
        self.name = name

    def start(self):
        if self.target is not None:
            self.target(*self.args, **self.kwargs)

    def is_alive(self):
        return False

    def join(self, timeout=None):
        return None


class FakeMbTemp:
    def __init__(self):
        self.running = False

    def start(self):
        self.running = True

    def stop(self):
        self.running = False


class FakeRamFollower:
    def __init__(self):
        self.submits = []

    def submit(self, rgb):
        self.submits.append(tuple(rgb))

    def stop(self):
        return None


class FakeFanCtrl:
    """Bang dieu khien quat gia; log thao tac giong phan cung trong Rust."""

    def __init__(self, spec, ops):
        self.spec = spec or {}
        self.ops = ops
        self.open_state = False
        self.channels = [
            {"id": str(i), "idx": i, "has_ctrl": True} for i in range(3)
        ]
        self.touched = set()

    @property
    def is_open(self):
        return self.open_state

    def open(self, reprobe=False):
        self.ops.append({"op": "fan_open", "reprobe": bool(reprobe)})
        err = self.spec.get("open_error")
        if err:
            raise Exception(str(err))
        self.open_state = True
        self.touched = set()
        return "FakeFan", len(self.channels)

    def snapshot(self):
        self.ops.append({"op": "fan_snapshot"})
        if not self.open_state:
            return []
        return [dict(c, pwm=0.0) for c in self.channels]

    def set_pwm(self, idx, pct):
        idx = int(idx)
        pct = max(0.0, min(100.0, float(pct)))
        self.ops.append({"op": "fan_set_pwm", "idx": idx, "pct": pct})
        err = self.spec.get("set_pwm_error")
        if err:
            raise Exception(str(err))
        if not self.open_state:
            return False
        if not any(c["idx"] == idx for c in self.channels):
            return False
        self.touched.add(idx)
        return True

    def set_bios(self, idx):
        idx = int(idx)
        self.ops.append({"op": "fan_bios", "idx": idx})
        if not self.open_state:
            return False
        self.touched.discard(idx)
        return any(c["idx"] == idx for c in self.channels)

    def restore_all_bios(self, only_touched=False):
        self.ops.append(
            {"op": "fan_restore_all", "only_touched": bool(only_touched)}
        )
        self.touched.clear()

    def close(self, restore_bios=True):
        self.ops.append(
            {"op": "fan_close", "restore_bios": bool(restore_bios)}
        )
        if restore_bios:
            self.touched.clear()
        self.open_state = False


class FakeFanRunner:
    def __init__(self, ctrl, cfg_get):
        self.ctrl = ctrl
        self.cfg_get = cfg_get
        self.running = False

    def start(self):
        if self.running:
            self.apply_now()
        else:
            self.running = True

    def apply_now(self):
        return None

    def stop(self, restore_bios=True):
        self.running = False
        self.ctrl.close(restore_bios=restore_bios)

    def redetect(self):
        try:
            self.ctrl.open(reprobe=True)
            self.running = True
        except Exception:
            pass

    def identify(self, idx, pct=75, secs=3.0):
        idx = int(idx)
        if not self.ctrl.is_open:
            try:
                self.ctrl.open(False)
            except Exception:
                return
        test_pct = max(int(pct), min(95, int(round(0.0 + 25))))
        try:
            self.ctrl.set_pwm(idx, test_pct)
        finally:
            try:
                fc = self.cfg_get()
                c = (fc.get("channels") or {}).get(str(idx), {})
                if c.get("mode", "bios") == "bios":
                    self.ctrl.set_bios(idx)
                else:
                    self.apply_now()
            except Exception:
                pass


class FakeRamLed:
    """EneDram gia; log thao tac da chuan hoa giong Rust."""

    EFFECT_CODES = dict(ene_dram.EFFECT_CODES)
    SWAP = {v: k for k, v in ene_dram.EFFECT_CODES.items()}

    def __init__(self, spec, ops):
        self.spec = spec or {}
        self.ops = ops
        self._devices = []
        self._verified = False

    def devices_list(self):
        out = []
        for d in self.spec.get("devices") or []:
            out.append({
                "bus_port": int(d.get("bus_port", 0)),
                "addr": int(d["addr"]),
                "name": str(d["name"]),
                "leds": int(d["leds"]),
            })
        return out

    def detect(self):
        self.ops.append({"op": "ene_detect"})
        err = self.spec.get("error")
        if err:
            raise Exception(str(err))
        found = self.devices_list()
        self._devices = copy.deepcopy(found)
        self._verified = True
        return copy.deepcopy(found)

    def _ensure(self):
        if not self._devices:
            self.detect()
        if not self._devices:
            raise Exception("Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.")

    @staticmethod
    def _scaled(colors, brightness):
        if not colors:
            src = [(255, 255, 255)]
        else:
            src = []
            for c in colors:
                if isinstance(c, str):
                    src.append(ene_dram.hex2rgb(c))
                else:
                    src.append(tuple(int(v) for v in tuple(c)[:3]))
            if not src:
                src = [(255, 255, 255)]
        k = max(0, min(100, int(brightness))) / 100.0
        out = []
        for r, g, b in src:
            out.append((
                max(0, min(255, int(round(r * k)))),
                max(0, min(255, int(round(g * k)))),
                max(0, min(255, int(round(b * k)))),
            ))
        return out

    def apply(self, effect, colors, speed=2, brightness=100):
        self._ensure()
        key = str(effect).strip().lower()
        if key not in self.EFFECT_CODES:
            raise Exception(f"Hiệu ứng LED RAM không hợp lệ: {effect!r}")
        conv = self._scaled(colors, brightness)
        speed = max(0, min(4, int(round(float(speed)))))
        for dev in self._devices:
            self.ops.append({
                "op": "ene_apply",
                "addr": int(dev["addr"]),
                "effect": key,
                "speed": speed,
                "color": list(conv[0]),
            })

    def off(self):
        self._ensure()
        for dev in self._devices:
            self.ops.append({"op": "ene_off", "addr": int(dev["addr"])})


def deep_merge(dst, src):
    for k, v in src.items():
        if isinstance(v, dict) and isinstance(dst.get(k), dict):
            deep_merge(dst[k], v)
        else:
            dst[k] = copy.deepcopy(v)
    return dst


def base_cfg():
    c = R1.base_cfg()
    c["ram_led"] = {
        "enabled": False, "sync_mb": True, "effect": "static",
        "color": "#ff0050", "brightness": 100, "speed": 2,
    }
    c["mb_fan"] = {
        "sel": "0", "hide_zero": True, "restore_on_exit": True, "preset": "",
        "channels": {
            "0": {"mode": "bios", "source": "cpu", "fixed": 50,
                  "pump": False, "min_pct": 30},
        },
    }
    return c


def run_case(scen, idx):
    base = os.path.join(ROOT, BASE_DIR, str(SEED), f"c{idx:03d}")
    shutil.rmtree(base, ignore_errors=True)
    appdata = os.path.join(base, "appdata")
    cfg_dir = os.path.join(appdata, "RogLcdStudio")
    os.makedirs(cfg_dir, exist_ok=True)
    os.environ["APPDATA"] = appdata
    os.environ["LOCALAPPDATA"] = appdata
    with open(os.path.join(cfg_dir, "config.json"), "w", encoding="utf-8") as fh:
        json.dump(scen["cfg"], fh, ensure_ascii=False)

    clock = RDA.FakeClock(start=NOW, step=0.25)
    ops = []
    aura_devices = []
    aura_spec = scen.get("aura")
    if aura_spec and aura_spec.get("present", True):
        dev = RDA.mk_device(
            path="fake-aura",
            fw=aura_spec.get("fw", "AULA3-AR36-0106"),
            n_argb=int(aura_spec.get("n_argb", 5)),
            mb_leds=int(aura_spec.get("mb_leds", 1)),
            open_error=aura_spec.get("open_error"),
        )
        aura_devices.append(dev)
    fake_hid = RDA.FakeHidModule(aura_devices, clock, 0.25, ops)

    fan_ops = []
    fan_ctrl = FakeFanCtrl(scen.get("fan") or {}, fan_ops)
    ene_ops = []
    ram_led = FakeRamLed(scen.get("ene") or {}, ene_ops)

    old_hid = sys.modules.get("hid")
    old_thread = threading.Thread
    old_aura_time = aura_mb.time
    old_start_rig = API.AstryxController._start_rig_detect
    old_fan_time = fan_mb.time
    sys.modules["hid"] = fake_hid
    threading.Thread = SyncThread
    aura_mb.time = clock
    API.AstryxController._start_rig_detect = lambda self: None
    old_excepthook = threading.excepthook
    try:
        ctrl = API.AstryxController()
        ctrl.mb_temp = FakeMbTemp()
        ctrl.ram_follower = FakeRamFollower()
        ctrl.fan_ctrl = fan_ctrl
        ctrl.fan_runner = FakeFanRunner(
            fan_ctrl, lambda: fan_mb.fill_cfg(ctrl.applied)
        )
        ctrl.ram_led = ram_led
        ctrl.window = None
        api = API.AstryxJsApi(ctrl)
        fake_time = R1.FakeTimeModule(clock)
        fan_mb.time = fake_time
        outs = []
        for call in scen.get("calls", []):
            fn = call["fn"]
            args = copy.deepcopy(call.get("args", []))
            try:
                r = getattr(api, fn)(*args)
                outs.append({"fn": fn, "out": r})
            except Exception as exc:  # noqa: BLE001
                outs.append({"fn": fn, "err": type(exc).__name__, "msg": str(exc)})
        applied = copy.deepcopy(ctrl.applied)
        saved = None
        p = os.path.join(cfg_dir, "config.json")
        if os.path.isfile(p):
            with open(p, "r", encoding="utf-8") as fh:
                saved = json.load(fh)
        return {
            "out": outs,
            "applied": applied,
            "saved": saved,
            "aura_ops": ops,
            "fan_ops": fan_ops,
            "ene_ops": ene_ops,
        }
    finally:
        threading.excepthook = old_excepthook
        threading.Thread = old_thread
        aura_mb.time = old_aura_time
        fan_mb.time = old_fan_time
        API.AstryxController._start_rig_detect = old_start_rig
        if old_hid is None:
            sys.modules.pop("hid", None)
        else:
            sys.modules["hid"] = old_hid


def call(fn, *args):
    return {"fn": fn, "args": list(args)}


def build_fixed():
    cases = []

    def add(name, calls, aura=None, fan=None, ene=None, cfg=None):
        c = base_cfg()
        if cfg:
            deep_merge(c, cfg)
        cases.append({
            "name": name,
            "cfg": c,
            "aura": aura if aura is not None else {},
            "fan": fan if fan is not None else {},
            "ene": ene if ene is not None else {"devices": []},
            "calls": calls,
        })

    add(
        "mb_led_apply_missing",
        [call("mb_led_apply")],
        aura={"present": False},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "mb_led_apply_static_sync",
        [
            call("mb_led_save", {
                "sync": True,
                "all": {"mode": "Static", "color": "#00ff00", "brightness": 80},
            }),
            call("mb_led_apply"),
        ],
        aura={"present": True, "fw": "AULA3-AR36-0106"},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "mb_led_apply_only_port",
        [
            call("mb_led_save", {
                "sync": False,
                "ports": {"g1": {"mode": "Static", "color": "#123456",
                                 "plug": "gen2", "leds": 12}},
            }),
            call("mb_led_apply", "g1"),
        ],
        aura={"present": True, "fw": "AUMA0-E6K5", "n_argb": 4, "mb_leds": 2},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "mb_led_apply_bad_port",
        [call("mb_led_apply", "khong_co")],
        aura={"present": True},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "mb_led_apply_ram_off",
        [call("mb_led_apply")],
        aura={"present": True},
        ene={"devices": [{"addr": 0x71, "name": "AUDA", "leds": 8}]},
        cfg={"ram_led": {"enabled": True, "sync_mb": True, "speed": 1},
             "mb_led": {"sync": True, "all": {"mode": "Static", "color": "#ff0000"}}},
    )
    add(
        "mb_led_all_off",
        [call("mb_led_all_off")],
        aura={"present": True},
        ene={"devices": [{"addr": 0x71, "name": "AUDA", "leds": 8}]},
        cfg={"ram_led": {"enabled": True, "effect": "static",
                         "color": "#00ff00"}},
    )
    add(
        "mb_led_detect_ok",
        [call("mb_led_detect")],
        aura={"present": True, "n_argb": 3, "mb_leds": 2},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "mb_led_identify_ok",
        [call("mb_led_identify", "g1")],
        aura={"present": True},
        cfg={"ram_led": {"enabled": False}},
    )
    add(
        "ram_info_present",
        [call("ram_led_info")],
        aura={"present": False},
        ene={"devices": [
            {"addr": 0x71, "name": "AUDA", "leds": 8},
            {"addr": 0x73, "name": "AUMA", "leds": 4},
        ]},
    )
    add(
        "ram_info_empty",
        [call("ram_led_info")],
        aura={"present": False},
        ene={"devices": []},
    )
    add(
        "mb_fan_save_not_apply",
        [call("mb_fan_save", {
            "channels": {"0": {"mode": "fixed", "fixed": 42}},
        }, False)],
        aura={"present": False},
    )
    add(
        "mb_fan_save_apply_now",
        [call("mb_fan_save", {
            "channels": {"0": {"mode": "fixed", "fixed": 42}},
        }, True)],
        aura={"present": False},
    )
    add(
        "mb_fan_apply_all_after_save",
        [
            call("mb_fan_save", {
                "channels": {"0": {"mode": "fixed", "fixed": 55}},
            }, False),
            call("mb_fan_apply_all"),
        ],
        aura={"present": False},
    )
    add(
        "mb_fan_identify",
        [call("mb_fan_identify", 0)],
        aura={"present": False},
    )
    add(
        "mb_fan_redetect",
        [call("mb_fan_redetect")],
        aura={"present": False},
    )
    return cases


def build_random(rng: random.Random, count=45):
    out = []
    fws = ["AULA3-AR36-0106", "AUMA0-E6K5", "AULA3-AR36-0106"]
    colors = ["#ff0000", "#00ff00", "#0000ff", "#ff8800", "#00ffff", "#ff00ff"]
    modes = ["Static", "Breathing", "Rainbow", "Theo nhiệt độ"]
    for i in range(count):
        aura_on = rng.random() < 0.85
        aura = {"present": aura_on}
        if aura_on:
            aura["fw"] = rng.choice(fws)
            aura["n_argb"] = rng.choice([0, 2, 4, 5])
            aura["mb_leds"] = rng.choice([0, 1, 2, 6])
            if rng.random() < 0.08:
                aura["open_error"] = "busy"
        fan_present = rng.random() < 0.8
        fan = {}
        if fan_present and rng.random() < 0.08:
            fan["open_error"] = "busy"
        ene_devs = []
        if rng.random() < 0.7:
            if rng.random() < 0.5:
                ene_devs.append({"addr": 0x71, "name": "AUDA", "leds": 8})
            if rng.random() < 0.5:
                ene_devs.append({"addr": 0x73, "name": "AUMA", "leds": 4})
        ene = {"devices": ene_devs}
        if rng.random() < 0.08:
            ene["error"] = "SMBus lỗi"
        cfg = {
            "ram_led": {
                "enabled": rng.random() < 0.55,
                "sync_mb": True, "speed": rng.randrange(0, 5),
                "brightness": rng.choice([50, 100]),
            },
            "mb_led": {
                "sync": rng.random() < 0.5,
                "all": {
                    "mode": rng.choice(modes),
                    "color": rng.choice(colors),
                    "brightness": rng.choice([50, 80, 100]),
                },
                "temp": {
                    "source": rng.choice(["cpu", "gpu", "water", "max"]),
                    "t_low": rng.choice([25, 30]),
                    "t_high": rng.choice([75, 80]),
                    "colors": rng.choice([
                        ["#0000ff", "#00ff00", "#ff0000"],
                        ["#00b4ff", "#8a2be2", "#ff0a2b"],
                    ]),
                },
            },
        }
        calls = []
        kind = rng.choice(["led", "led", "ram", "fan", "mixed"])
        if kind in ("led", "mixed"):
            calls.append(call("mb_led_save", {
                "sync": rng.random() < 0.55,
                "all": {
                    "mode": rng.choice(modes),
                    "color": rng.choice(colors),
                    "brightness": rng.choice([50, 80, 100]),
                },
            }))
            only = rng.choice([None, "g1", "g2", "khong_co"])
            if only is None:
                calls.append(call("mb_led_apply"))
            else:
                calls.append(call("mb_led_apply", only))
            if rng.random() < 0.35:
                calls.append(call("mb_led_identify", rng.choice(["g1", "g2", "bad"])))
            if rng.random() < 0.25:
                calls.append(call("mb_led_detect"))
            if rng.random() < 0.25:
                calls.append(call("mb_led_all_off"))
        if kind in ("ram", "mixed"):
            calls.append(call("ram_led_info"))
            if rng.random() < 0.7:
                calls.append(call("ram_led_save", {
                    "enabled": rng.choice([True, False]),
                    "sync_mb": rng.choice([True, False]),
                    "effect": rng.choice(["static", "breathing", "off"]),
                    "color": rng.choice(colors),
                    "brightness": rng.choice([50, 100]),
                    "speed": rng.randrange(0, 5),
                }))
        if kind in ("fan", "mixed"):
            patch = {
                "channels": {
                    "0": {
                        "mode": rng.choice(["bios", "fixed", "curve"]),
                        "fixed": rng.randrange(20, 101),
                        "pump": rng.choice([True, False]),
                        "min_pct": rng.choice([30, 45, 60]),
                        "source": rng.choice(["cpu", "gpu", "ram", "water", "ssd"]),
                    },
                },
                "restore_on_exit": rng.choice([True, False]),
                "sel": rng.choice(["0", "1"]),
            }
            calls.append(call("mb_fan_save", patch, rng.choice([True, False])))
            if rng.random() < 0.6:
                calls.append(call("mb_fan_apply_all"))
            if rng.random() < 0.4:
                calls.append(call("mb_fan_identify", rng.choice([0, 1, "1"])))
            if rng.random() < 0.3:
                calls.append(call("mb_fan_redetect"))
        if not calls:
            calls.append(call("mb_led_apply"))
        full = base_cfg()
        deep_merge(full, cfg)
        out.append({
            "name": f"rand_{i:02d}_{kind}",
            "cfg": full,
            "aura": aura,
            "fan": fan,
            "ene": ene,
            "calls": calls,
        })
    return out


def main():
    global SEED
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    SEED = args.seed
    cases = build_fixed() + build_random(random.Random(SEED), 45)
    os.makedirs(os.path.join(ROOT, BASE_DIR, str(SEED)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as fh:
        for i, scen in enumerate(cases):
            res = run_case(scen, i)
            line = {
                "name": scen["name"],
                "args": {
                    "cfg": copy.deepcopy(scen["cfg"]),
                    "aura": copy.deepcopy(scen.get("aura") or {}),
                    "fan": copy.deepcopy(scen.get("fan") or {}),
                    "ene": copy.deepcopy(scen.get("ene") or {}),
                    "calls": copy.deepcopy(scen["calls"]),
                },
                "out": enc(res["out"]),
                "applied": enc(res["applied"]),
                "saved": enc(res["saved"]),
                "aura_ops": enc(res["aura_ops"]),
                "fan_ops": enc(res["fan_ops"]),
                "ene_ops": enc(res["ene_ops"]),
            }
            fh.write(json.dumps(line, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(f"{len(cases)} ca, seed={SEED}")


if __name__ == "__main__":
    main()
