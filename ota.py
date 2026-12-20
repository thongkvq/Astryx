"""
Cap nhat OTA qua GitHub Releases (repo public thongkvq/Astryx).

Chi dung thu vien chuan; khong phu thuoc pywebview/PIL. Machine state nam o
Updater; moi viec mang chay trong luong daemon. Xem .delegate/ota-contract.md.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from urllib.parse import urlparse

API_URL = "https://api.github.com/repos/thongkvq/Astryx/releases/latest"
ALLOWED_HOSTS = frozenset({
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
})
CHUNK = 256 * 1024
ASSET_PREFIX = "Astryx_Setup_"
MAX_RELEASE_BYTES = 4 * 1024 * 1024
NOTES_LIMIT = 4000
CHECK_INTERVAL = 12 * 3600          # giay: tu kiem tra lai moi 12 gio
AUTO_CHECK_DELAY = 90.0            # giay: sau khoi dong moi kiem tra lan dau
DEFAULT_UPDATE = {"auto_check": True, "skip_version": "", "last_check": 0, "notified_version": ""}
DETACHED_PROCESS = 0x00000008
CREATE_NEW_PROCESS_GROUP = 0x00000200

_VER_RE = re.compile(r"^[vV]?(\d+)\.(\d+)\.(\d+)$")
_HEX = set("0123456789abcdef")


class OtaError(Exception):
    """Loi co thong diep tieng Viet de hien thang cho nguoi dung."""


class OtaCancelled(OtaError):
    """Nguoi dung huy tai."""


def _read_version():
    for base in (getattr(sys, "_MEIPASS", None), os.path.dirname(os.path.abspath(__file__))):
        if base:
            try:
                with open(os.path.join(base, "VERSION"), encoding="utf-8-sig") as f:
                    return f.read().strip()
            except OSError:
                pass
    return "0.0.0"


VERSION = _read_version()


# ------------------------------------------------------------- ham thuan --
def parse_version(tag):
    """'v1.2.3' -> (1, 2, 3); sai dinh dang -> ValueError."""
    if isinstance(tag, str):
        s = tag.strip()
    else:
        s = ""
    m = _VER_RE.match(s)
    if not m:
        raise ValueError(f"Phiên bản không hợp lệ: {tag!r}")
    return tuple(int(x) for x in m.groups())


def _fmt_version(v):
    if isinstance(v, (tuple, list)):
        return ".".join(str(int(x)) for x in v)
    return ".".join(str(x) for x in parse_version(v))


def _as_tuple(v):
    if isinstance(v, (tuple, list)):
        return tuple(int(x) for x in v)
    return parse_version(v)


def is_newer(latest, current):
    """True khi latest > current. Tag hong -> False (khong bao gio ha cap)."""
    try:
        return _as_tuple(latest) > _as_tuple(current)
    except (ValueError, TypeError):
        return False


def pick_asset(release, version):
    """Tim asset ten dung Astryx_Setup_<x.y.z>.exe (khop version cua tag)."""
    try:
        name = f"{ASSET_PREFIX}{_fmt_version(version)}.exe"
    except (ValueError, TypeError):
        return None
    assets = (release or {}).get("assets") if isinstance(release, dict) else None
    for a in assets or []:
        if isinstance(a, dict) and str(a.get("name") or "").lower() == name.lower():
            return a
    return None


def parse_digest(asset):
    """Lay sha256 hex tu asset['digest'] dang 'sha256:<hex>'; khong hop le -> ''."""
    if not isinstance(asset, dict):
        return ""
    d = str(asset.get("digest") or "").strip()
    if ":" not in d:
        return ""
    algo, _, h = d.partition(":")
    if algo.strip().lower() != "sha256":
        return ""
    h = h.strip().lower()
    if len(h) != 64 or any(c not in _HEX for c in h):
        return ""
    return h


def allowed_url(url):
    """Chi cho https va host trong danh sach GitHub."""
    if not isinstance(url, str) or not url:
        return False
    try:
        p = urlparse(url)
    except ValueError:
        return False
    if p.scheme.lower() != "https":
        return False
    if p.username or p.password:
        return False
    host = (p.hostname or "").lower()
    return host in ALLOWED_HOSTS


def summarize_release(release, current):
    """Tom tat release thanh cac truong UpdateState + kiem tra asset/digest."""
    out = {
        "latest": "", "tag": "", "name": "", "notes": "", "url": "",
        "size": 0, "published_at": "", "sha256": "", "asset_url": "",
        "error": "", "newer": False,
    }
    if not isinstance(release, dict):
        out["error"] = "Dữ liệu phát hành không hợp lệ."
        return out
    tag = str(release.get("tag_name") or "").strip()
    out["tag"] = tag
    out["name"] = str(release.get("name") or tag)
    out["notes"] = str(release.get("body") or "")[:NOTES_LIMIT]
    out["url"] = str(release.get("html_url") or "")
    out["published_at"] = str(release.get("published_at") or "")
    try:
        ver = parse_version(tag)
    except ValueError:
        out["error"] = f"Tag phát hành không hợp lệ: {tag or '(trống)'}"
        return out
    out["latest"] = _fmt_version(ver)
    try:
        cur = parse_version(current)
    except ValueError:
        out["error"] = f"Phiên bản hiện tại không hợp lệ: {current!r}"
        return out
    out["newer"] = ver > cur
    if not out["newer"]:
        return out                      # dang dung ban moi nhat / ban cu hon -> none
    asset = pick_asset(release, ver)
    if not asset:
        out["error"] = f"Bản {tag} chưa có bộ cài"
        return out
    try:
        out["size"] = int(asset.get("size") or 0)
    except (TypeError, ValueError):
        out["size"] = 0
    asset_url = str(asset.get("browser_download_url") or "")
    out["asset_url"] = asset_url
    out["sha256"] = parse_digest(asset)
    if not asset_url or not allowed_url(asset_url):
        out["error"] = "Đường dẫn bộ cài không hợp lệ (chỉ tải từ HTTPS của GitHub)."
        return out
    if not out["sha256"]:
        out["error"] = f"Bản {tag} không có mã SHA-256, không cài để an toàn"
        return out
    if out["size"] <= 0:
        out["error"] = f"Bản {tag} thiếu kích thước bộ cài."
        return out
    return out


# ----------------------------------------------------------------- mang --
def _open_url(opener, req, timeout):
    if opener is None:
        return urllib.request.urlopen(req, timeout=timeout)
    if hasattr(opener, "open"):
        return opener.open(req, timeout=timeout)
    return opener(req, timeout=timeout)


def _user_agent(version=None):
    return f"Astryx-Updater/{version or VERSION}"


def fetch_latest(timeout=15, opener=None):
    """Goi GitHub API /releases/latest; tra dict release. Loi -> OtaError tieng Viet."""
    req = urllib.request.Request(API_URL, headers={
        "Accept": "application/vnd.github+json",
        "User-Agent": _user_agent(),
    }, method="GET")
    try:
        with _open_url(opener, req, timeout) as resp:
            final = resp.geturl() if hasattr(resp, "geturl") else API_URL
            if not allowed_url(final):
                raise OtaError("Địa chỉ GitHub trả về không hợp lệ.")
            status = getattr(resp, "status", None)
            if status is None and hasattr(resp, "getcode"):
                status = resp.getcode()
            if status is not None and int(status) >= 400:
                raise OtaError(f"GitHub trả lỗi HTTP {status}.")
            raw = resp.read(MAX_RELEASE_BYTES + 1)
    except OtaError:
        raise
    except urllib.error.HTTPError as e:
        raise OtaError(f"Không kết nối được GitHub: HTTP {e.code}") from e
    except urllib.error.URLError as e:
        raise OtaError(f"Không kết nối được GitHub: {e.reason}") from e
    except Exception as e:
        raise OtaError(f"Không kết nối được GitHub: {e}") from e
    if len(raw) > MAX_RELEASE_BYTES:
        raise OtaError("Dữ liệu GitHub quá lớn.")
    try:
        data = json.loads(raw.decode("utf-8") if isinstance(raw, (bytes, bytearray)) else raw)
    except Exception as e:
        raise OtaError(f"Dữ liệu GitHub không hợp lệ: {e}") from e
    if not isinstance(data, dict):
        raise OtaError("Dữ liệu GitHub không hợp lệ.")
    return data


def _remove(path):
    try:
        os.remove(path)
    except OSError:
        pass


def download(url, dest, sha256, size, progress_cb=None, cancel_event=None, opener=None):
    """Tai bo cai vao dest.part, kiem size + sha256 roi moi doi ten thanh dest.

    progress_cb(done, total); huy (cancel_event) -> xoa .part va raise OtaCancelled.
    """
    if not allowed_url(url):
        raise OtaError("Chỉ tải bộ cài từ HTTPS của GitHub.")
    expect_hash = str(sha256 or "").strip().lower()
    if len(expect_hash) != 64 or any(c not in _HEX for c in expect_hash):
        raise OtaError("Bản cập nhật thiếu mã SHA-256 hợp lệ, không tải.")
    try:
        expect_size = int(size or 0)
    except (TypeError, ValueError):
        expect_size = 0
    if expect_size <= 0:
        raise OtaError("Bản cập nhật thiếu kích thước bộ cài.")
    if cancel_event is not None and cancel_event.is_set():
        raise OtaCancelled("Đã huỷ tải bộ cài.")
    dest = os.fspath(dest)
    part = dest + ".part"
    parent = os.path.dirname(os.path.abspath(dest))
    try:
        os.makedirs(parent, exist_ok=True)
    except OSError as e:
        raise OtaError(f"Không tạo được thư mục tải cập nhật: {e}") from e
    req = urllib.request.Request(url, headers={
        "Accept": "application/octet-stream",
        "User-Agent": _user_agent(),
    }, method="GET")
    try:
        _remove(part)
        hasher = hashlib.sha256()
        done = 0
        with _open_url(opener, req, 60) as resp:
            final = resp.geturl() if hasattr(resp, "geturl") else url
            if not allowed_url(final):
                raise OtaError("Đường dẫn tải bị chuyển sang host không hợp lệ, đã huỷ.")
            status = getattr(resp, "status", None)
            if status is None and hasattr(resp, "getcode"):
                status = resp.getcode()
            if status is not None and int(status) >= 400:
                raise OtaError(f"Tải bộ cài lỗi: HTTP {status}")
            if progress_cb:
                try:
                    progress_cb(0, expect_size)
                except Exception:
                    pass
            with open(part, "wb") as f:
                while True:
                    if cancel_event is not None and cancel_event.is_set():
                        raise OtaCancelled("Đã huỷ tải bộ cài.")
                    chunk = resp.read(CHUNK)
                    if not chunk:
                        break
                    if cancel_event is not None and cancel_event.is_set():
                        raise OtaCancelled("Đã huỷ tải bộ cài.")
                    f.write(chunk)
                    hasher.update(chunk)
                    done += len(chunk)
                    if done > expect_size:
                        raise OtaError("Tệp tải về sai kích thước, đã xoá.")
                    if progress_cb:
                        try:
                            progress_cb(done, expect_size)
                        except Exception:
                            pass
        if done != expect_size:
            raise OtaError("Tệp tải về sai kích thước, đã xoá.")
        got = hasher.hexdigest()
        if got != expect_hash:
            raise OtaError("Tệp tải về không khớp SHA-256, đã xoá để an toàn.")
        os.replace(part, dest)
        return dest
    except OtaCancelled:
        _remove(part)
        raise
    except OtaError:
        _remove(part)
        raise
    except urllib.error.HTTPError as e:
        _remove(part)
        raise OtaError(f"Không kết nối được GitHub: HTTP {e.code}") from e
    except urllib.error.URLError as e:
        _remove(part)
        raise OtaError(f"Không kết nối được GitHub: {e.reason}") from e
    except Exception as e:
        _remove(part)
        raise OtaError(f"Không kết nối được GitHub: {e}") from e


# ------------------------------------------------------------- cai dat --
def install_command(path, log_path):
    """Danh sach tham so chay bo cai Inno; KHONG co /TASKS (giu lua chon cu)."""
    return [
        str(path),
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/RESTARTAPP=1",
        # khong tu boc nhay: subprocess.list2cmdline se them \" ma Inno (ParamStr) khong hieu;
        # duong dan co dau cach thi list2cmdline tu boc ca tham so trong nhay.
        "/LOG=" + str(log_path),
    ]


def launch_installer(cmd):
    """Chay bo cai tach roi (detached) quyen thua ke tu app. Tra Popen."""
    flags = (DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP) if sys.platform == "win32" else 0
    return subprocess.Popen(list(cmd), creationflags=flags, close_fds=True)


def cleanup(directory, current):
    """Xoa .part va cac bo cai version <= current; giu install.log. Tra list da xoa."""
    removed = []
    try:
        names = os.listdir(directory)
    except OSError:
        return removed
    try:
        cur = parse_version(current)
    except ValueError:
        cur = None
    for name in names:
        p = os.path.join(directory, name)
        if not os.path.isfile(p):
            continue
        low = name.lower()
        kill = False
        if low.endswith(".part"):
            kill = True
        elif low.startswith(ASSET_PREFIX.lower()) and low.endswith(".exe") and cur is not None:
            stem = name[len(ASSET_PREFIX):-len(".exe")]
            try:
                ver = parse_version(stem)
            except ValueError:
                ver = None
            if ver is not None and ver <= cur:
                kill = True
        if kill:
            try:
                os.remove(p)
                removed.append(p)
            except OSError:
                pass
    return removed


def updates_dir():
    """%LOCALAPPDATA%\\Astryx\\updates; tao thu muc neu can."""
    base = os.environ.get("LOCALAPPDATA") or os.path.expanduser("~")
    d = os.path.join(base, "Astryx", "updates")
    os.makedirs(d, exist_ok=True)
    return d


def fill_cfg(cfg):
    """Dam bao cfg['update'] du truong hop le; tra chinh dict do."""
    u = cfg.setdefault("update", {})
    if not isinstance(u, dict):
        u = {}
        cfg["update"] = u
    if not isinstance(u.get("auto_check"), bool):
        u["auto_check"] = True
    sv = u.get("skip_version")
    u["skip_version"] = _norm_ver(sv) if isinstance(sv, str) else ""
    try:
        lc = int(u.get("last_check") or 0)
    except (TypeError, ValueError):
        lc = 0
    u["last_check"] = max(0, lc)
    nv = u.get("notified_version")
    u["notified_version"] = _norm_ver(nv) if isinstance(nv, str) else ""
    return u


def _norm_ver(v):
    s = str(v or "").strip()
    if s[:1] in ("v", "V"):
        s = s[1:]
    return s


def _hash_file(path):
    h = hashlib.sha256()
    n = 0
    with open(path, "rb") as f:
        while True:
            chunk = f.read(CHUNK)
            if not chunk:
                break
            h.update(chunk)
            n += len(chunk)
    return h.hexdigest(), n


# ------------------------------------------------------------- updater --
class Updater:
    """May trang thai cap nhat OTA: idle/checking/none/available/downloading/ready/installing/error."""

    def __init__(self, current, cfg, save_cfg=None, log=None, notify=None, quit_cb=None,
                 launcher=None, opener=None, dir_fn=None, clock=None, quit_delay=1.5,
                 fetch_fn=None):
        self.current = str(current or "")
        self._cfg = cfg
        self._save_cfg = save_cfg
        self._log_fn = log or (lambda _m: None)
        self._notify = notify
        self._quit_cb = quit_cb
        self._launcher = launcher or launch_installer
        self._opener = opener
        self._dir_fn = dir_fn or updates_dir
        self._clock = clock or time.time
        self.quit_delay = float(quit_delay)
        self._fetch = fetch_fn or fetch_latest
        self._lock = threading.RLock()
        self._stop = threading.Event()
        self._cancel = threading.Event()
        self._file = ""
        self._asset_url = ""
        self._sha256 = ""
        self._asset_name = ""
        u = fill_cfg(cfg)
        self._state = self._blank()
        self._state["auto_check"] = bool(u.get("auto_check", True))
        self._state["skip_version"] = str(u.get("skip_version") or "")

    def _blank(self):
        return {
            "ok": True, "state": "idle", "current": self.current, "latest": "",
            "tag": "", "name": "", "notes": "", "published_at": "", "url": "",
            "size": 0, "progress": 0.0, "error": "", "checked_at": 0,
            "auto_check": True, "skip_version": "",
        }

    # -- helpers --
    def _log(self, msg):
        try:
            self._log_fn(msg)
        except Exception:
            pass

    def _safe_save(self):
        if self._save_cfg is None:
            return
        try:
            self._save_cfg()
        except Exception as e:
            self._log(f"Lưu cấu hình cập nhật lỗi: {e}")

    def info(self):
        u = fill_cfg(self._cfg)
        with self._lock:
            self._state["auto_check"] = bool(u.get("auto_check", True))
            self._state["skip_version"] = str(u.get("skip_version") or "")
            return dict(self._state)

    def telemetry(self):
        with self._lock:
            return {
                "state": self._state["state"],
                "latest": self._state["latest"],
                "progress": self._state["progress"],
            }

    def stop(self):
        """Dung hen gio gia khi app thoat; huy tai neu dang tai."""
        self._stop.set()
        with self._lock:
            if self._state["state"] == "downloading":
                self._cancel.set()

    # -- check --
    def check(self, force=False):
        with self._lock:
            if self._state["state"] in ("checking", "downloading", "installing"):
                return dict(self._state)
            if not force:
                u = fill_cfg(self._cfg)
                try:
                    last = int(u.get("last_check") or 0)
                except (TypeError, ValueError):
                    last = 0
                if last > 0 and self._clock() - last < CHECK_INTERVAL:
                    return dict(self._state)
            self._state.update(state="checking", error="", progress=0.0)
            out = dict(self._state)
        threading.Thread(target=self._check_worker, daemon=True, name="OtaCheck").start()
        return out

    def _notify_once(self, st):
        u = fill_cfg(self._cfg)
        latest = _norm_ver(st.get("latest") or "")
        tag = _norm_ver(st.get("tag") or "")
        skip = _norm_ver(u.get("skip_version") or "")
        if skip and skip in (latest, tag):
            return
        notified = _norm_ver(u.get("notified_version") or "")
        if notified and notified in (latest, tag):
            return
        if not self._notify:
            return
        try:
            self._notify(f"Astryx {latest} đã có. Mở Cài đặt để cập nhật.")
        except Exception as e:
            self._log(f"Thông báo khay cập nhật lỗi: {e}")
            return
        u["notified_version"] = latest or tag
        self._safe_save()

    def _check_worker(self):
        summary = None
        err = ""
        try:
            release = self._fetch(timeout=15, opener=self._opener)
            summary = summarize_release(release, self.current)
        except OtaError as e:
            err = str(e)
        except Exception as e:
            err = str(e) if str(e).startswith("Không kết nối được GitHub") else \
                f"Không kết nối được GitHub: {e}"
        now = int(self._clock())
        u = fill_cfg(self._cfg)
        u["last_check"] = now
        if summary is None or summary.get("error"):
            msg = err or summary.get("error") or "Kiểm tra cập nhật lỗi."
            with self._lock:
                self._state.update(state="error", error=msg, progress=0.0, checked_at=now)
            self._safe_save()
            self._log(f"Kiểm tra cập nhật lỗi: {msg}")
            return
        with self._lock:
            self._state.update(
                state="available" if summary["newer"] else "none",
                latest=summary["latest"], tag=summary["tag"], name=summary["name"],
                notes=summary["notes"], url=summary["url"],
                published_at=summary["published_at"], size=summary["size"],
                error="", progress=0.0, checked_at=now,
            )
            if summary["newer"]:
                self._asset_url = summary["asset_url"]
                self._sha256 = summary["sha256"]
                self._asset_name = os.path.basename(urlparse(summary["asset_url"]).path)
            else:
                self._asset_url = ""
                self._sha256 = ""
                self._asset_name = ""
        self._safe_save()
        if summary["newer"]:
            self._log(f"Có bản cập nhật {summary['tag']} (v{summary['latest']}); "
                      f"đang dùng v{self.current}.")
            self._notify_once(self.info())
        else:
            self._log(f"Kiểm tra cập nhật: đang dùng bản mới nhất (v{self.current}).")

    # -- download --
    def download(self):
        with self._lock:
            st = self._state
            if st["state"] != "available":
                return dict(st)
            if not self._asset_url or not self._sha256 or int(st.get("size") or 0) <= 0:
                self._state.update(state="error", error="Thiếu thông tin bộ cài cập nhật.")
                return dict(self._state)
            try:
                folder = self._dir_fn()
            except Exception as e:
                msg = f"Không tạo được thư mục tải cập nhật: {e}"
                self._state.update(state="error", error=msg)
                return dict(self._state)
            name = self._asset_name or f"{ASSET_PREFIX}{st['latest']}.exe"
            dest = os.path.join(folder, os.path.basename(name))
            url = self._asset_url
            sha = self._sha256
            size = int(st["size"])
            tag = st["tag"] or st["latest"]
            self._file = dest
            self._cancel = threading.Event()
            self._state.update(state="downloading", progress=0.0, error="")
            out = dict(self._state)
        threading.Thread(target=self._download_worker, args=(url, dest, sha, size, tag),
                         daemon=True, name="OtaDownload").start()
        self._log(f"Bắt đầu tải bộ cài cập nhật {name} ({size} byte)...")
        return out

    def _progress(self, done, total):
        try:
            p = float(done) / float(total) if total else 0.0
        except (TypeError, ValueError, ZeroDivisionError):
            p = 0.0
        with self._lock:
            if self._state["state"] == "downloading":
                self._state["progress"] = round(max(0.0, min(1.0, p)), 4)

    def _download_worker(self, url, dest, sha, size, tag):
        try:
            download(url, dest, sha, size, self._progress, self._cancel, opener=self._opener)
        except OtaCancelled:
            with self._lock:
                self._state.update(state="available", progress=0.0, error="")
            self._log("Đã huỷ tải bộ cài cập nhật.")
            return
        except Exception as e:
            msg = str(e) if isinstance(e, OtaError) else f"Không kết nối được GitHub: {e}"
            with self._lock:
                self._state.update(state="error", progress=0.0, error=msg)
            self._log(f"Tải bộ cài lỗi: {msg}")
            return
        with self._lock:
            self._state.update(state="ready", progress=1.0, error="")
        self._log(f"Đã tải xong bộ cài {tag}: {os.path.basename(dest)} (SHA-256 {sha}).")

    def cancel(self):
        with self._lock:
            if self._state["state"] == "downloading":
                self._cancel.set()
            return dict(self._state)

    # -- install --
    def install(self):
        with self._lock:
            st = self._state
            if st["state"] != "ready":
                return dict(st)
            path = self._file
            sha = self._sha256
            size = int(st.get("size") or 0)
            self._state.update(state="installing", error="")
        if not path or not os.path.isfile(path):
            with self._lock:
                self._state.update(state="error", error="Bộ cài không còn trên đĩa, hãy tải lại.",
                                   progress=0.0)
            self._log("Bộ cài cập nhật không còn trên đĩa, hãy tải lại.")
            return self.info()
        try:
            got, n = _hash_file(path)
        except OSError as e:
            with self._lock:
                self._state.update(state="error", error=f"Không đọc được bộ cài: {e}", progress=0.0)
            self._log(f"Không đọc được bộ cài cập nhật: {e}")
            return self.info()
        if got != sha or (size > 0 and n != size):
            with self._lock:
                self._state.update(state="error",
                                   error="Bộ cài không khớp SHA-256, không chạy để an toàn.",
                                   progress=0.0)
            self._log("Bộ cài cập nhật không khớp SHA-256, không chạy để an toàn.")
            return self.info()
        log_path = os.path.join(os.path.dirname(os.path.abspath(path)), "install.log")
        cmd = install_command(path, log_path)
        try:
            self._launcher(cmd)
        except Exception as e:
            msg = f"Không chạy được bộ cài: {e}"
            with self._lock:
                self._state.update(state="error", error=msg, progress=0.0)
            self._log(msg)
            return self.info()
        self._log(f"Đang chạy bộ cài cập nhật {os.path.basename(path)}...")
        threading.Thread(target=self._quit_soon, daemon=True, name="OtaQuit").start()
        return self.info()

    def _quit_soon(self):
        if self._stop.wait(self.quit_delay):
            return
        cb = self._quit_cb
        if not cb:
            return
        try:
            cb()
        except Exception as e:
            self._log(f"Thoát để cài cập nhật lỗi: {e}")

    # -- cau hinh --
    def set_auto(self, on):
        with self._lock:
            u = fill_cfg(self._cfg)
            u["auto_check"] = bool(on)
            self._state["auto_check"] = bool(on)
            out = dict(self._state)
        self._safe_save()
        return out

    def skip(self, version):
        v = _norm_ver(version)
        with self._lock:
            u = fill_cfg(self._cfg)
            u["skip_version"] = v
            self._state["skip_version"] = v
            out = dict(self._state)
        self._safe_save()
        return out
