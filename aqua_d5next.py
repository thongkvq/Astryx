"""Doc D5 NEXT (Aqua Computer USB HID 0C70:F00E) - CHI DOC, khong ghi thiet bi.

Input report 1 (162 byte), byte 0 la report ID 1. So 16 bit big-endian, lay tu
driver Linux aquacomputer_d5next.c. 0x7FFF = khong co du lieu. Khong bao gio
goi write/send_feature_report.
"""

from __future__ import annotations

import copy
import math
import struct
import threading
import time

VID = 0x0C70
PID = 0xF00E
INTERFACE = 1
USAGE_PAGE = 0xFF00
REPORT_LEN = 162
NO_DATA = 0x7FFF

FIRMWARE_OFF = 0x0D
POWER_CYCLES_OFF = 0x18
V12_OFF = 0x37
V5_OFF = 0x39
COOLANT_OFF = 0x57
FLOW_OFF = 0x59
PUMP_BASE = 0x6C
FAN_BASE = 0x5F

_CHANNEL_FIELDS = ("pct", "rpm", "watt", "ma", "volt")
_VALUE_FIELDS = ("coolant", "flow_lh", "v12", "v5", "firmware", "power_cycles", "pump", "fan")


def _u16(buf: bytes, off: int) -> int | None:
    if off < 0 or off + 2 > len(buf):
        return None
    raw = struct.unpack_from(">H", buf, off)[0]
    return None if raw == NO_DATA else raw


def _u32(buf: bytes, off: int) -> int | None:
    if off < 0 or off + 4 > len(buf):
        return None
    return struct.unpack_from(">I", buf, off)[0]


def _scale(buf: bytes, off: int, div: float, *, zero_none: bool = False) -> float | None:
    raw = _u16(buf, off)
    if raw is None:
        return None
    if zero_none and raw == 0:
        return None
    value = raw / div
    if not math.isfinite(value):
        return None
    return round(value, 2)


def _empty_channel() -> dict:
    return {name: None for name in _CHANNEL_FIELDS}


def empty_values() -> dict:
    out = {name: None for name in _VALUE_FIELDS}
    out["pump"] = _empty_channel()
    out["fan"] = _empty_channel()
    return out


def empty_snapshot(connected: bool = False) -> dict:
    return {"connected": bool(connected), **empty_values(), "ts": time.time()}


def valid_report(buf) -> bool:
    """Chi nhan report bat dau bang ID 1 va du 162 byte."""
    if not buf:
        return False
    try:
        data = bytes(buf)
    except Exception:
        return False
    return len(data) >= REPORT_LEN and data[0] == 1


def _decode_channel(buf: bytes, base: int) -> dict:
    return {
        "pct": _scale(buf, base + 0, 100.0),
        "rpm": _u16(buf, base + 8),
        "watt": _scale(buf, base + 6, 100.0),
        "ma": _u16(buf, base + 4),
        "volt": _scale(buf, base + 2, 100.0),
    }


def decode_report(buf) -> dict:
    """Giai ma report 162 byte thanh cac truong do (khong gom connected/ts)."""
    out = empty_values()
    if not valid_report(buf):
        return out
    data = bytes(buf)

    out["firmware"] = _u16(data, FIRMWARE_OFF)
    out["power_cycles"] = _u32(data, POWER_CYCLES_OFF)
    out["v12"] = _scale(data, V12_OFF, 100.0)
    out["v5"] = _scale(data, V5_OFF, 100.0)
    out["coolant"] = _scale(data, COOLANT_OFF, 100.0)
    # Cam bien luu luong: l/h x10; 0 hoac 0x7FFF = khong co.
    out["flow_lh"] = _scale(data, FLOW_OFF, 10.0, zero_none=True)
    out["pump"] = _decode_channel(data, PUMP_BASE)
    out["fan"] = _decode_channel(data, FAN_BASE)
    return out


class D5NextReader:
    """Doc nen D5 NEXT: luong daemon 1 giay/lan, cam/rut thu lai sau 5 giay."""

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
            self._thread = threading.Thread(target=self._run, daemon=True, name="D5Next")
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
                    snap[k] = copy.deepcopy(values[k])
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
            self._safe_log("D5 NEXT: không có thư viện hid (bỏ qua).")
            return

        connected = False
        first_missing_logged = False
        while not self._stop.is_set():
            try:
                dev = self._open(hid)
                if dev is None:
                    raise RuntimeError("không thấy thiết bị 0C70:F00E")
            except Exception as e:
                if not first_missing_logged:
                    first_missing_logged = True
                    self._safe_log(f"D5 NEXT: chưa kết nối ({e}) – thử lại mỗi 5 giây.")
                if connected:
                    connected = False
                    self._set_snapshot(False)
                    self._safe_log("D5 NEXT: đã mất kết nối – thử lại sau 5 giây.")
                else:
                    self._set_snapshot(False)
                self._stop.wait(5.0)
                continue

            while not self._stop.is_set():
                try:
                    buf = self._read(dev)
                    if not valid_report(buf):
                        raise RuntimeError("report rỗng hoặc không hợp lệ")
                    vals = decode_report(buf)
                    if not connected:
                        connected = True
                        self._safe_log("D5 NEXT: đã kết nối (0C70:F00E).")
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
                        self._safe_log(f"D5 NEXT: đã mất kết nối ({e}) – thử lại sau 5 giây.")
                    break
                self._stop.wait(1.0)

            if dev is not None:
                try:
                    dev.close()
                except Exception:
                    pass
            if not self._stop.is_set():
                self._stop.wait(5.0)


_shared: D5NextReader | None = None
_shared_lock = threading.Lock()


def shared(log=print) -> D5NextReader:
    """Mot bo doc dung chung cho SensorHub / controller (mo HID mot lan)."""
    global _shared
    with _shared_lock:
        if _shared is None:
            _shared = D5NextReader(log)
        elif callable(log) and _shared.log is not log:
            _shared.log = log
        return _shared


def stop_shared():
    global _shared
    with _shared_lock:
        reader = _shared
    if reader is not None:
        reader.stop()
