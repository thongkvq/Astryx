"""Cau hinh nhom 'water' (nuoc lam mat): mac dinh, kiem tra, duong cong quat, canh bao."""

from __future__ import annotations

import copy
import math

DEFAULT_WATER = {"source": "auto", "alarm_temp": 40.0, "alarm_pressure_mbar": None}
DEFAULT_CURVE_POINTS = [[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]]
DEFAULT_CURVE_HYST = 1.0
ALARM_TEMP_MIN, ALARM_TEMP_MAX = 25.0, 70.0
ALARM_PRESSURE_MIN, ALARM_PRESSURE_MAX = -600.0, 600.0


def fill_cfg(cfg: dict) -> dict:
    """Dam bao cfg['water'] du truong hop le; tra ve chinh dict do."""
    w = cfg.setdefault("water", {})
    if not isinstance(w, dict):
        w = {}
        cfg["water"] = w
    src = w.get("source")
    if not isinstance(src, str) or not src.strip():
        src = "auto"
    w["source"] = src.strip()

    if "alarm_temp" in w and w.get("alarm_temp") is None:
        w["alarm_temp"] = None
    else:
        try:
            t = float(w.get("alarm_temp", DEFAULT_WATER["alarm_temp"]))
        except (TypeError, ValueError):
            t = DEFAULT_WATER["alarm_temp"]
        if not math.isfinite(t):
            t = DEFAULT_WATER["alarm_temp"]
        w["alarm_temp"] = max(ALARM_TEMP_MIN, min(ALARM_TEMP_MAX, round(t, 1)))

    ap = w.get("alarm_pressure_mbar", None)
    if ap is None:
        w["alarm_pressure_mbar"] = None
    else:
        try:
            p = float(ap)
        except (TypeError, ValueError):
            p = None
        if p is None or not math.isfinite(p):
            w["alarm_pressure_mbar"] = None
        else:
            w["alarm_pressure_mbar"] = max(ALARM_PRESSURE_MIN, min(ALARM_PRESSURE_MAX, round(p, 1)))
    return w


def default_curve() -> dict:
    """Duong cong quat mac dinh cho nguon nhiet 'water'."""
    return {
        "ok": True,
        "points": copy.deepcopy(DEFAULT_CURVE_POINTS),
        "hyst": DEFAULT_CURVE_HYST,
    }


def evaluate_alarm(temp, pressure_mbar, w: dict) -> dict | None:
    """Tra ve {'type': 'temp'|'pressure', 'message': ...} hoac None.

    Nguong ap suat la nguong thap: ap suat < alarm_pressure_mbar thi canh bao.
    """
    w = w or {}
    alarm = None
    at = w.get("alarm_temp")
    if temp is not None and at is not None:
        try:
            t, thr = float(temp), float(at)
            if math.isfinite(t) and math.isfinite(thr) and t > thr:
                alarm = {
                    "type": "temp",
                    "message": f"Cảnh báo nhiệt nước: {t:.1f}°C (ngưỡng {thr:.1f}°C).",
                }
        except (TypeError, ValueError):
            pass
    if alarm is None:
        ap = w.get("alarm_pressure_mbar")
        if pressure_mbar is not None and ap is not None:
            try:
                p, thr = float(pressure_mbar), float(ap)
                if math.isfinite(p) and math.isfinite(thr) and p < thr:
                    alarm = {
                        "type": "pressure",
                        "message": f"Cảnh báo áp suất LEAKSHIELD: {p:.1f} mbar (ngưỡng {thr:.1f} mbar).",
                    }
            except (TypeError, ValueError):
                pass
    return alarm
