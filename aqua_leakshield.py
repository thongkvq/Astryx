"""Doc LEAKSHIELD (Aqua Computer USB HID 0C70:F014) - CHI DOC, khong ghi thiet bi.

Buffer report 512 byte, byte 0 la report ID 1. Offset tinh tu dau buffer co
report ID, lay tu driver Linux aquacomputer_d5next.c. So 16 bit big-endian;
0x7FFF = khong co du lieu. Khong bao gio goi write/send_feature_report.
"""

from __future__ import annotations

import copy
import math
import struct
import threading
import time

VID = 0x0C70
PID = 0xF014
INTERFACE = 1
USAGE_PAGE = 0xFF00
REPORT_LEN = 512
NO_DATA = 0x7FFF

TEMP1_OFF = 265
PRESSURE_OFF = 285
TEMP2_OFF = 287
P_MIN_OFF = 291
P_TARGET_OFF = 293
P_MAX_OFF = 295
PUMP_OFF = 101
FLOW_OFF = 111
RESERVOIR_OFF = 313
FILLED_OFF = 311

_VALUE_FIELDS = (
    "pressure_mbar",
    "pressure_min",
    "pressure_target",
    "pressure_max",
    "temp1",
    "temp2",
    "pump_rpm",
    "flow_lh",
    "reservoir_ml",
    "filled_ml",
)


def _u16(buf: bytes, off: int) -> int | None:
    if off < 0 or off + 2 > len(buf):
        return None
    return struct.unpack_from(">H", buf, off)[0]


def _s16(buf: bytes, off: int) -> int | None:
    if off < 0 or off + 2 > len(buf):
        return None
    return struct.unpack_from(">h", buf, off)[0]


def empty_values() -> dict:
    return {name: None for name in _VALUE_FIELDS}


def empty_snapshot(connected: bool = False) -> dict:
    return {"connected": bool(connected), **empty_values(), "ts": time.time()}


def _scale(buf: bytes, off: int, div: float, *, signed: bool = False,
           zero_none: bool = False) -> float | None:
    raw_u = _u16(buf, off)
    if raw_u is None or raw_u == NO_DATA:
        return None
    if zero_none and raw_u == 0:
        return None
    raw = _s16(buf, off) if signed else raw_u
    if raw is None:
        return None
    value = raw / div
    if not math.isfinite(value):
        return None
    return round(value, 2)


def decode_report(buf) -> dict:
    """Giai ma report 512 byte thanh cac truong do (khong gom connected/ts)."""
    out = empty_values()
    if not buf:
        return out
    data = bytes(buf)
    # Mot so ban hidapi tra thieu byte report ID -> bu lai cho du offset.
    if len(data) == REPORT_LEN - 1:
        data = b"\x01" + data
    if len(data) < 315:
        return out

    out["pressure_mbar"] = _scale(data, PRESSURE_OFF, 10.0, signed=True)
    out["pressure_min"] = _scale(data, P_MIN_OFF, 10.0)
    out["pressure_target"] = _scale(data, P_TARGET_OFF, 10.0)
    out["pressure_max"] = _scale(data, P_MAX_OFF, 10.0)
    # Driver x10 = milli°C -> raw / 100 = °C. 0 hoac 0x7FFF = khong gan cam bien.
    out["temp1"] = _scale(data, TEMP1_OFF, 100.0, zero_none=True)
    out["temp2"] = _scale(data, TEMP2_OFF, 100.0, zero_none=True)
    out["pump_rpm"] = _scale(data, PUMP_OFF, 1.0, zero_none=True)
    out["flow_lh"] = _scale(data, FLOW_OFF, 10.0)          # dL/h -> l/h
    out["reservoir_ml"] = _scale(data, RESERVOIR_OFF, 1.0)
    out["filled_ml"] = _scale(data, FILLED_OFF, 1.0)
    return out


class LeakshieldReader:
    """Doc nen LEAKSHIELD: luong daemon 1 giay/lan, cam/rut thu lai sau 5 giay."""

    def __init__(self, log=print):
        self.log = log
        self._life_lock = threading.Lock()
        self._snap_lock = threading.Lock()
        self._snap = empty_snapshot(False)
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._open_logged = False

    # ---------- vong doi ----------
    def start(self):
        with self._life_lock:
            if self._thread is not None and self._thread.is_alive():
                return self
            self._stop.clear()
            self._thread = threading.Thread(target=self._run, daemon=True, name="Leakshield")
            self._thread.start()
            return self

    def stop(self):
        self._stop.set()
        with self._life_lock:
            thread = self._thread
        if thread is not None and thread.is_alive() and thread is not threading.current_thread():
            thread.join(timeout=2.0)
        with self._life_lock:
            self._thread = None

    def snapshot(self) -> dict:
        with self._snap_lock:
            return copy.deepcopy(self._snap)

    # ---------- noi bo ----------
    def _safe_log(self, msg: str):
        try:
            self.log(msg)
        except Exception:
            pass

    def _set_snapshot(self, connected: bool, values: dict | None = None):
        snap = empty_snapshot(bool(connected))
        if values:
            for k in _VALUE_FIELDS:
                if k in values:
                    snap[k] = values[k]
        with self._snap_lock:
            self._snap = snap

    @staticmethod
    def _candidates(hid):
        devs = hid.enumerate(VID, PID)

        def rank(d):
            iface = d.get("interface_number")
            page = d.get("usage_page")
            if iface == INTERFACE and page == USAGE_PAGE:
                return 0
            if iface == INTERFACE:
                return 1
            if page == USAGE_PAGE:
                return 2
            return 3

        return sorted(devs or [], key=rank)

    def _open(self, hid):
        for d in self._candidates(hid):
            h = hid.device()
            try:
                h.open_path(d["path"])
                return h
            except Exception:
                try:
                    h.close()
                except Exception:
                    pass
        return None

    @staticmethod
    def _read(dev) -> bytes:
        try:
            raw = dev.read(REPORT_LEN, 1100)
        except TypeError:
            raw = dev.read(REPORT_LEN)
        return bytes(raw) if raw else b""

    def _run(self):
        try:
            import hid  # noqa: PLC0415
        except Exception:
            self._safe_log("LEAKSHIELD: không có thư viện hid (bỏ qua).")
            return

        connected = False
        first_missing_logged = False
        while not self._stop.is_set():
            try:
                dev = self._open(hid)
                if dev is None:
                    raise RuntimeError("không thấy thiết bị 0C70:F014")
            except Exception as e:
                if not first_missing_logged:
                    first_missing_logged = True
                    self._safe_log(f"LEAKSHIELD: chưa kết nối ({e}) – thử lại mỗi 5 giây.")
                if connected:
                    connected = False
                    self._set_snapshot(False)
                    self._safe_log("LEAKSHIELD: đã mất kết nối – thử lại sau 5 giây.")
                else:
                    self._set_snapshot(False)
                self._stop.wait(5.0)
                continue

            while not self._stop.is_set():
                try:
                    buf = self._read(dev)
                    if not buf:
                        raise RuntimeError("read rỗng")
                    vals = decode_report(buf)
                    if not connected:
                        connected = True
                        self._safe_log("LEAKSHIELD: đã kết nối (0C70:F014).")
                    self._set_snapshot(True, vals)
                except Exception as e:
                    try:
                        dev.close()
                    except Exception:
                        pass
                    dev = None
                    was = connected
                    connected = False
                    self._set_snapshot(False)
                    if was:
                        self._safe_log(f"LEAKSHIELD: đã mất kết nối ({e}) – thử lại sau 5 giây.")
                    break
                self._stop.wait(1.0)

            if dev is not None:
                try:
                    dev.close()
                except Exception:
                    pass
            if not self._stop.is_set():
                self._stop.wait(5.0)


_shared: LeakshieldReader | None = None
_shared_lock = threading.Lock()


def shared(log=print) -> LeakshieldReader:
    """Mot bo doc dung chung cho SensorHub / controller (mo HID mot lan)."""
    global _shared
    with _shared_lock:
        if _shared is None:
            _shared = LeakshieldReader(log)
        elif callable(log) and _shared.log is not log:
            _shared.log = log
        return _shared


def stop_shared():
    global _shared
    with _shared_lock:
        reader = _shared
    if reader is not None:
        reader.stop()
