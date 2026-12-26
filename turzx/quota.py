"""Đọc `state.json` của quota-tray và dựng khối `"quota"` cho Metrics.

quota-tray (app riêng của chủ máy) ghi trạng thái quota Claude/Gemini/OpenCode tại
`<thư mục gốc>\\<COMPUTERNAME>\\state.json`. Module này chỉ đọc file đó, không ghi,
không gọi mạng, và không bao giờ raise ra vòng lặp chính.

Nơi tìm file, theo thứ tự ưu tiên:
1. `cfg["turzx"]["quota_state"]`: đường dẫn thẳng tới state.json.
2. Biến môi trường `ASTRYX_QUOTA_ROOT`: một hoặc nhiều thư mục gốc, cách nhau bằng `;`,
   thử lần lượt. Ví dụ `\\\\nas\\share\\quota-tray\\state;Z:\\quota-tray\\state`. Nên đặt
   đường UNC trước: Astryx chạy quyền Admin nên không thấy ổ mạng đã map.
Không có cả hai thì không đọc gì, màn TURZX không hiện quota.
"""

from __future__ import annotations

import json
import os
import time
from datetime import datetime, timedelta, timezone
from typing import Any

#: Biến môi trường chứa thư mục gốc quota-tray (nhiều thư mục cách nhau bằng ";").
#: Không ghi cứng đường dẫn máy riêng trong code (repo public).
STATE_ROOT_ENV = "ASTRYX_QUOTA_ROOT"
STATE_FILENAME = "state.json"

#: quota-tray cũ hơn mốc này thì coi là cũ (hiển thị mờ + nhãn "cũ").
STALE_AFTER = timedelta(minutes=15)

#: Đọc lại file tối đa mỗi 30 giây (vòng lặp chạy mỗi giây).
CACHE_TTL_SECONDS = 30.0

#: Nhãn bucket trong các nguồn khác nhau -> nhãn hiển thị trên màn.
LABELS = {
    "5h": "5h",
    "rolling": "5h",
    "tuần": "tuần",
    "tuan": "tuần",
    "weekly": "tuần",
    "tháng": "tháng",
    "thang": "tháng",
    "monthly": "tháng",
}

#: id pool trong quota-tray -> id pool trong Metrics (thứ tự hiển thị cố định).
META_POOLS = (
    ("chatgpt", "GPT Plus"),
    ("chatgptbiz", "GPT Biz"),
    ("gemini", "Gemini"),
    ("opencode", "DeepSeek"),  # chủ máy dùng DeepSeek qua OpenCode Go
)
META_POOL_IDS = {
    "chatgpt": "chatgpt",
    "chatgpt-business": "chatgptbiz",
    "gemini": "gemini",
    "opencode-go": "opencode",
}

# key = đường dẫn tuyệt đối -> {"checked": monotonic, "mtime": float | None, "doc": Any}
_CACHE: dict[str, dict[str, Any]] = {}


def state_roots() -> list[str]:
    """Các thư mục gốc lấy từ biến môi trường ASTRYX_QUOTA_ROOT, giữ thứ tự, bỏ trùng và ô trống."""
    roots: list[str] = []
    for part in (os.environ.get(STATE_ROOT_ENV) or "").split(";"):
        part = part.strip().strip('"')
        if part and part not in roots:
            roots.append(part)
    return roots


def _candidates() -> list[str]:
    if os.name != "nt":
        return []
    name = (os.environ.get("COMPUTERNAME") or "").strip().lower()
    if not name:
        return []
    out: list[str] = []
    for root in state_roots():
        p = os.path.join(root, name, STATE_FILENAME)
        if p not in out:
            out.append(p)
    return out


def default_state_path() -> str | None:
    """Đường dẫn chính tới state.json (thư mục gốc đầu tiên); None khi không phải Windows,
    thiếu COMPUTERNAME hoặc chưa đặt ASTRYX_QUOTA_ROOT."""
    c = _candidates()
    return c[0] if c else None


def state_paths(override: str | None = None) -> list[str]:
    """Danh sách đường dẫn state.json theo thứ tự thử.

    Có `override` (cfg["turzx"]["quota_state"]) thì chỉ thử đúng đường đó.
    Không có thì thử từng thư mục gốc trong ASTRYX_QUOTA_ROOT theo thứ tự.
    """
    if override:
        return [os.fspath(override)]
    return _candidates()


def clear_cache() -> None:
    """Xoá cache đọc file (dùng trong test)."""
    _CACHE.clear()


# -- đọc file (có cache) ---------------------------------------------------
def _read_doc(path: str | os.PathLike[str]) -> Any:
    key = os.path.abspath(os.fspath(path))
    now = time.monotonic()
    entry = _CACHE.get(key)
    if entry is not None and (now - entry["checked"]) < CACHE_TTL_SECONDS:
        return entry["doc"]

    try:
        mtime: float | None = os.stat(key).st_mtime
    except OSError:
        mtime = None

    # Trong 30 giây kế mà file không đổi mtime thì dùng lại, không đọc lại.
    if entry is not None and mtime is not None and mtime == entry["mtime"]:
        entry["checked"] = now
        return entry["doc"]

    doc: Any = None
    if mtime is not None:
        try:
            with open(key, "r", encoding="utf-8") as fh:
                doc = json.load(fh)
        except (OSError, ValueError):
            doc = None
    _CACHE[key] = {"checked": now, "mtime": mtime, "doc": doc}
    return doc


# -- dựng khối quota -------------------------------------------------------
def load(path: str | os.PathLike[str] | None = None, now: datetime | None = None) -> dict | None:
    """Đọc state.json và trả khối `"quota"`; None khi thiếu/hỏng/file không đọc được.

    `path` là đường dẫn cụ thể (ví dụ từ cfg["turzx"]["quota_state"]). Bỏ trống thì
    thử lần lượt các thư mục gốc trong ASTRYX_QUOTA_ROOT (xem `state_paths`).
    """
    paths = [os.fspath(path)] if path else state_paths()
    for candidate in paths:
        try:
            doc = _read_doc(candidate)
        except Exception:  # noqa: BLE001 — quota hỏng không được giết vòng lặp
            continue
        if not isinstance(doc, dict):
            continue
        try:
            return _build(doc, now)
        except Exception:  # noqa: BLE001 — dữ liệu lạ (sai kiểu) thì bỏ khối quota
            continue
    return None


def _build(doc: dict[str, Any], now: datetime | None) -> dict[str, Any]:
    pools: list[dict[str, Any]] = []
    claude = _claude_pool(doc.get("claude"))
    if claude is not None:
        pools.append(claude)
    quota_section = doc.get("quota")
    for pool_id, name in META_POOLS:
        pool = _meta_pool(quota_section, pool_id, name)
        if pool is not None:
            pools.append(pool)
    return {"stale": _is_stale(doc.get("saved_at"), now), "pools": pools}


def _claude_pool(section: Any) -> dict[str, Any] | None:
    data = section.get("data") if isinstance(section, dict) else None
    if not isinstance(data, dict):
        return None
    if data.get("logged_in") is False:
        return None
    fallback_verdict = data.get("verdict")
    buckets: list[dict[str, Any]] = []
    raw_buckets = data.get("buckets")
    if isinstance(raw_buckets, list):
        for item in raw_buckets:
            bucket = _bucket(item, left_key="left", fallback_verdict=fallback_verdict)
            if bucket is not None:
                buckets.append(bucket)
    if not buckets:
        return None
    return {"id": "claude", "name": "Claude", "buckets": buckets}


def _meta_pool(section: Any, pool_id: str, name: str) -> dict[str, Any] | None:
    data = section.get("data") if isinstance(section, dict) else None
    raw_pools = data.get("pools") if isinstance(data, dict) else None
    if not isinstance(raw_pools, list):
        return None
    for raw in raw_pools:
        if not isinstance(raw, dict):
            continue
        if META_POOL_IDS.get(str(raw.get("id") or "")) != pool_id:
            continue
        buckets: list[dict[str, Any]] = []
        raw_buckets = raw.get("buckets")
        if isinstance(raw_buckets, list):
            for item in raw_buckets:
                bucket = _bucket(item, left_key="remaining", percent_from_fraction=True)
                if bucket is not None:
                    buckets.append(bucket)
        if not buckets:
            return None
        return {"id": pool_id, "name": name, "buckets": buckets}
    return None


def _bucket(
    item: Any,
    *,
    left_key: str,
    percent_from_fraction: bool = False,
    fallback_verdict: Any = None,
) -> dict[str, Any] | None:
    if not isinstance(item, dict):
        return None
    label = _map_label(item.get("label") or item.get("window"))
    left = _left(item.get(left_key), percent_from_fraction)
    reset = item.get("reset")
    verdict = item.get("verdict")
    if verdict is None:
        verdict = fallback_verdict
    return {
        "label": label,
        "left": left,
        "reset": reset if isinstance(reset, str) and reset else None,
        "verdict": verdict if isinstance(verdict, str) and verdict else None,
    }


def _map_label(value: Any) -> str:
    if not isinstance(value, str):
        return ""
    key = value.strip()
    return LABELS.get(key) or LABELS.get(key.lower()) or key


def _left(value: Any, percent_from_fraction: bool = False) -> float | None:
    num = _to_float(value)
    if num is None:
        return None
    if percent_from_fraction and num <= 1.0:
        num *= 100.0
    return _clamp(num)


def _to_float(value: Any) -> float | None:
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, (int, float)):
        return float(value)
    if isinstance(value, str):
        try:
            return float(value.strip().replace("%", "").replace(",", "."))
        except ValueError:
            return None
    return None


def _clamp(value: float) -> float:
    return max(0.0, min(100.0, value))


# -- thời gian -------------------------------------------------------------
def _parse_dt(value: Any) -> datetime | None:
    if not isinstance(value, str) or not value.strip():
        return None
    try:
        dt = datetime.fromisoformat(value.strip().replace("Z", "+00:00"))
    except ValueError:
        return None
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=timezone.utc)
    return dt.astimezone(timezone.utc)


def _is_stale(saved_at: Any, now: datetime | None) -> bool:
    saved = _parse_dt(saved_at)
    if saved is None:
        return True
    if now is None:
        ref = datetime.now(timezone.utc)
    elif now.tzinfo is None:
        ref = now.replace(tzinfo=timezone.utc)
    else:
        ref = now.astimezone(timezone.utc)
    return (ref - saved) > STALE_AFTER
