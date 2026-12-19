"""Doc cam bien HWiNFO64 qua registry VSB (HKCU\\Software\\HWiNFO64\\VSB).

Tra ve dict cung dang khoa voi HwinfoSensors (shared memory):
    {"<Sensor> / <Label>": (value: float, unit: str)}

Thread-safe, cache 1 giay. Khong co HWiNFO (hoac khong phai Windows) -> {}.
Gia tri HWiNFO co the dung dau phay nghin hoac thap phan kieu Viet.
"""

from __future__ import annotations

import json
import math
import re
import sys
import threading
import time
from pathlib import Path

VSB_KEY = r"Software\HWiNFO64\VSB"
CACHE_TTL = 1.0
# Sensor bi an trong HWiNFO de lai lo hong trong day index, nen chi dung khi
# gap MAX_GAP index trong lien tiep.
MAX_GAP = 64

_lock = threading.Lock()
_cache: dict[str, tuple[float, str]] = {}
_cache_ts = 0.0

_NUM_RE = re.compile(r"[-+]?\d[\d.,]*")
# Don vi ma phan thap phan gan nhu khong bao gio dung -> dau phay/cham 3 so la nghin.
_INT_UNITS = {
    "rpm", "mhz", "khz", "hz", "kb", "mb", "gb", "tb", "b", "byte", "bytes",
}


def _locale_float(text: str, unit: str = "") -> float | None:
    """Chuoi so kieu HWiNFO -> float; ho tro 1.234,56 / 1,234.56 / 251,762,738."""
    raw = str(text or "").strip().replace("\u00a0", "").replace(" ", "")
    if not raw or not re.fullmatch(r"[-+]?\d[\d.,]*", raw):
        return None
    sign = 1.0
    if raw[0] in "+-":
        if raw[0] == "-":
            sign = -1.0
        raw = raw[1:]
    if not raw:
        return None
    has_dot = "." in raw
    has_com = "," in raw
    int_unit = (unit or "").strip().lower() in _INT_UNITS
    if has_dot and has_com:
        if raw.rfind(".") > raw.rfind(","):
            raw = raw.replace(",", "")
        else:
            raw = raw.replace(".", "").replace(",", ".")
    elif has_dot:
        if raw.count(".") > 1:
            raw = raw.replace(".", "")
        elif int_unit and len(raw.split(".")[1]) == 3:
            raw = raw.replace(".", "")
    elif has_com:
        if raw.count(",") > 1:
            raw = raw.replace(",", "")
        elif int_unit and len(raw.split(",")[1]) == 3:
            raw = raw.replace(",", "")
        else:
            raw = raw.replace(",", ".")
    try:
        value = float(raw) * sign
    except ValueError:
        return None
    return value if math.isfinite(value) else None


def parse_value(text) -> tuple[float | None, str]:
    """'31 °C' -> (31.0, '°C'); 'Không' -> (None, '')."""
    s = str(text if text is not None else "").replace("\u00a0", " ").strip()
    if not s:
        return None, ""
    m = _NUM_RE.search(s)
    if not m:
        return None, ""
    unit = s[m.end():].strip()
    return _locale_float(m.group(0), unit), unit


def _row_value(row: dict) -> tuple[float | None, str]:
    value_text = row.get("value")
    value, unit = parse_value(value_text) if value_text is not None else (None, "")
    raw = row.get("value_raw")
    if raw is not None and str(raw).strip() != "":
        parsed = _locale_float(str(raw), unit)
        if parsed is not None:
            return parsed, unit
    return value, unit


def rows_to_dict(rows) -> dict[str, tuple[float, str]]:
    """Danh sach dong VSB -> {"<Sensor> / <Label>": (float, unit)}."""
    out: dict[str, tuple[float, str]] = {}
    for row in rows or []:
        if not isinstance(row, dict):
            continue
        sensor = str(row.get("sensor") or "").strip()
        label = str(row.get("label") or "").strip()
        if not sensor or not label:
            continue
        value, unit = _row_value(row)
        if value is None:
            continue
        out[f"{sensor} / {label}"] = (value, unit)
    return out


def load_fixture(path: str | Path) -> list[dict]:
    """Doc snapshot JSON cung hinh dang voi read_registry()."""
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(data, list):
        return []
    return [dict(row) for row in data if isinstance(row, dict)]


def _query(reg, key, name):
    try:
        return reg.QueryValueEx(key, name)[0]
    except OSError:
        return None


def read_registry(key_path: str = VSB_KEY, registry=None) -> list[dict]:
    """Doc toan bo dong HWiNFO tu registry (chi Windows). Loi -> []."""
    reg = registry
    if reg is None:
        if sys.platform != "win32":
            return []
        import winreg as reg  # noqa: PLC0415
    rows: list[dict] = []
    try:
        with reg.OpenKey(reg.HKEY_CURRENT_USER, key_path) as key:
            index, gap = 0, 0
            while gap < MAX_GAP:
                sensor = _query(reg, key, f"Sensor{index}")
                if sensor is None:
                    gap += 1
                    index += 1
                    continue
                gap = 0
                rows.append(
                    {
                        "index": index,
                        "sensor": str(sensor),
                        "label": _query(reg, key, f"Label{index}"),
                        "value": _query(reg, key, f"Value{index}"),
                        "value_raw": _query(reg, key, f"ValueRaw{index}"),
                    }
                )
                index += 1
    except Exception:
        return []
    return rows


def read(force: bool = False) -> dict[str, tuple[float, str]]:
    """Doc HWiNFO registry (cache 1 giay, thread-safe). Khong co HWiNFO -> {}."""
    global _cache_ts
    if sys.platform != "win32":
        return {}
    with _lock:
        now = time.monotonic()
        if not force and _cache_ts and now - _cache_ts < CACHE_TTL:
            return dict(_cache)
        try:
            rows = read_registry()
        except Exception:
            rows = []
        data = rows_to_dict(rows)
        _cache.clear()
        _cache.update(data)
        _cache_ts = time.monotonic()
        return dict(data)


def clear_cache() -> None:
    """Xoa cache (dung cho test / khi can doc lai ngay)."""
    global _cache_ts
    with _lock:
        _cache.clear()
        _cache_ts = 0.0
