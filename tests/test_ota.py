"""Test OTA (ota.py): ham thuan, download, install command, cleanup, Updater state machine."""

from __future__ import annotations

import hashlib
import io
import json
import os
import shutil
import sys
import tempfile
import threading
import time
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import ota

GOOD_URL = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe"
GOOD_SHA = "a" * 64


def _release(tag="v1.0.2", name=None, digest="sha256:" + GOOD_SHA, url=GOOD_URL, size=5,
             asset_name=None):
    asset = {
        "name": asset_name or f"Astryx_Setup_{tag.lstrip('v')}.exe",
        "size": size,
        "browser_download_url": url,
    }
    if digest is not None:
        asset["digest"] = digest
    return {
        "tag_name": tag,
        "name": name or f"Astryx {tag.lstrip('v')}",
        "body": "Ghi chú phát hành",
        "html_url": "https://github.com/thongkvq/Astryx/releases/tag/" + tag,
        "published_at": "2026-12-20T00:00:00Z",
        "assets": [asset],
    }


class _Resp:
    """Response gia: context manager, geturl, read theo khoi, status."""

    def __init__(self, data=b"", url=GOOD_URL, status=200, chunks=None):
        self._data = chunks if chunks is not None else [data]
        self._url = url
        self.status = status
        self._i = 0
        self._buf = b""

    def geturl(self):
        return self._url

    def getcode(self):
        return self.status

    def read(self, n=-1):
        while not self._buf and self._i < len(self._data):
            self._buf = self._data[self._i]
            self._i += 1
        if not self._buf:
            return b""
        if n is None or n < 0:
            out, self._buf = self._buf, b""
            return out
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


class _Opener:
    def __init__(self, resp):
        self.resp = resp if isinstance(resp, list) else None
        self._one = resp if not isinstance(resp, list) else None
        self.reqs = []

    def open(self, req, timeout=None):
        self.reqs.append((req, timeout))
        if self._one is not None:
            return self._one
        return self.resp.pop(0)

    def __call__(self, req, timeout=None):
        return self.open(req, timeout)


class TestPure(unittest.TestCase):
    def test_parse_version(self):
        self.assertEqual(ota.parse_version("v1.2.3"), (1, 2, 3))
        self.assertEqual(ota.parse_version("1.2.3"), (1, 2, 3))
        with self.assertRaises(ValueError):
            ota.parse_version("v1.2")
        with self.assertRaises(ValueError):
            ota.parse_version("abc")
        with self.assertRaises(ValueError):
            ota.parse_version("v1.2.3-beta")
        with self.assertRaises(ValueError):
            ota.parse_version("")
        with self.assertRaises(ValueError):
            ota.parse_version(None)

    def test_is_newer(self):
        self.assertTrue(ota.is_newer("v1.0.10", "v1.0.9"))
        self.assertTrue(ota.is_newer("1.0.10", "1.0.9"))
        self.assertTrue(ota.is_newer((1, 2, 0), "1.1.9"))
        self.assertFalse(ota.is_newer("v1.0.2", "v1.0.2"))
        self.assertFalse(ota.is_newer("v1.0.1", "v1.0.2"))
        # Tag hong -> khong coi la moi (khong ha cap / khong loi ra API)
        self.assertFalse(ota.is_newer("v1.2", "v1.0.0"))
        self.assertFalse(ota.is_newer("abc", "v1.0.0"))

    def test_pick_asset(self):
        rel = _release(tag="v1.0.2")
        a = ota.pick_asset(rel, "1.0.2")
        self.assertIsNotNone(a)
        self.assertEqual(a["name"], "Astryx_Setup_1.0.2.exe")
        self.assertIsNone(ota.pick_asset(rel, "1.0.3"))
        self.assertIsNone(ota.pick_asset(_release(tag="v1.0.2", asset_name="Other_Setup_1.0.2.exe"), "1.0.2"))
        self.assertIsNone(ota.pick_asset({}, "1.0.2"))
        self.assertIsNone(ota.pick_asset(rel, "bad"))

    def test_parse_digest(self):
        self.assertEqual(ota.parse_digest({"digest": "sha256:" + GOOD_SHA}), GOOD_SHA)
        self.assertEqual(ota.parse_digest({"digest": "SHA256:" + GOOD_SHA.upper()}), GOOD_SHA)
        self.assertEqual(ota.parse_digest({}), "")
        self.assertEqual(ota.parse_digest({"digest": "md5:" + GOOD_SHA}), "")
        self.assertEqual(ota.parse_digest({"digest": "sha256:zz"}), "")
        self.assertEqual(ota.parse_digest(None), "")

    def test_allowed_url(self):
        self.assertTrue(ota.allowed_url(GOOD_URL))
        self.assertTrue(ota.allowed_url("https://api.github.com/repos/thongkvq/Astryx/releases/latest"))
        self.assertTrue(ota.allowed_url("https://objects.githubusercontent.com/x.exe"))
        self.assertTrue(ota.allowed_url("https://release-assets.githubusercontent.com/x.exe"))
        self.assertFalse(ota.allowed_url("http://github.com/x.exe"))
        self.assertFalse(ota.allowed_url("https://evil.example/x.exe"))
        self.assertFalse(ota.allowed_url("https://github.com.evil.example/x.exe"))
        self.assertFalse(ota.allowed_url("file:///C:/x.exe"))
        self.assertFalse(ota.allowed_url(""))
        self.assertFalse(ota.allowed_url(None))

    def test_summarize_newer(self):
        s = ota.summarize_release(_release(), "1.0.1")
        self.assertEqual(s["error"], "")
        self.assertTrue(s["newer"])
        self.assertEqual(s["latest"], "1.0.2")
        self.assertEqual(s["tag"], "v1.0.2")
        self.assertEqual(s["name"], "Astryx 1.0.2")
        self.assertEqual(s["notes"], "Ghi chú phát hành")
        self.assertEqual(s["size"], 5)
        self.assertEqual(s["sha256"], GOOD_SHA)
        self.assertEqual(s["asset_url"], GOOD_URL)
        self.assertEqual(s["published_at"], "2026-12-20T00:00:00Z")
        self.assertIn("/releases/tag/v1.0.2", s["url"])

    def test_summarize_notes_truncated(self):
        rel = _release()
        rel["body"] = "x" * 5000
        self.assertEqual(len(ota.summarize_release(rel, "1.0.1")["notes"]), 4000)

    def test_summarize_same_or_older_none(self):
        s = ota.summarize_release(_release(tag="v1.0.1"), "1.0.1")
        self.assertFalse(s["newer"])
        self.assertEqual(s["error"], "")
        s = ota.summarize_release(_release(tag="v1.0.0"), "1.0.1")
        self.assertFalse(s["newer"])
        self.assertEqual(s["error"], "")

    def test_summarize_bad_tag(self):
        s = ota.summarize_release(_release(tag="v1.2"), "1.0.1")
        self.assertFalse(s["newer"])
        self.assertNotEqual(s["error"], "")

    def test_summarize_missing_asset(self):
        rel = _release(tag="v1.0.2", asset_name="Wrong_Setup_1.0.2.exe")
        s = ota.summarize_release(rel, "1.0.1")
        self.assertEqual(s["error"], "Bản v1.0.2 chưa có bộ cài")
        self.assertTrue(s["newer"])

    def test_summarize_missing_digest(self):
        s = ota.summarize_release(_release(tag="v1.0.2", digest=None), "1.0.1")
        self.assertEqual(s["error"], "Bản v1.0.2 không có mã SHA-256, không cài để an toàn")
        self.assertEqual(s["sha256"], "")

    def test_summarize_bad_asset_url(self):
        s = ota.summarize_release(_release(url="http://github.com/x/Astryx_Setup_1.0.2.exe"), "1.0.1")
        self.assertNotEqual(s["error"], "")
        s = ota.summarize_release(_release(url="https://evil.example/Astryx_Setup_1.0.2.exe"), "1.0.1")
        self.assertNotEqual(s["error"], "")

    def test_install_command(self):
        cmd = ota.install_command(r"C:\x\Astryx_Setup_1.0.2.exe", r"C:\u\install.log")
        self.assertEqual(cmd[0], r"C:\x\Astryx_Setup_1.0.2.exe")
        self.assertIn("/VERYSILENT", cmd)
        self.assertIn("/SUPPRESSMSGBOXES", cmd)
        self.assertIn("/NORESTART", cmd)
        self.assertIn("/RESTARTAPP=1", cmd)
        self.assertIn(r'/LOG=C:\u\install.log', cmd)
        # dong lenh that: khong co \" (Inno khong hieu), co dau cach thi boc ca tham so
        import subprocess as _sp
        line = _sp.list2cmdline(ota.install_command(r"C:\a b\Astryx_Setup_1.0.2.exe", r"C:\a b\install.log"))
        self.assertIn('"/LOG=C:\\a b\\install.log"', line)
        self.assertNotIn('\\"', line)
        self.assertFalse(any(str(t).upper().startswith("/TASKS") for t in cmd))
        self.assertEqual(len(cmd), 6)

    def test_fetch_latest(self):
        body = json.dumps(_release()).encode("utf-8")
        resp = _Resp(body, url=ota.API_URL)
        op = _Opener(resp)
        data = ota.fetch_latest(timeout=7, opener=op)
        self.assertEqual(data["tag_name"], "v1.0.2")
        req, timeout = op.reqs[0]
        self.assertEqual(timeout, 7)
        self.assertEqual(req.get_header("Accept"), "application/vnd.github+json")
        self.assertTrue(req.get_header("User-agent").startswith("Astryx-Updater/"))

    def test_fetch_latest_network_error(self):
        class _Bad:
            def open(self, req, timeout=None):
                raise OSError("mất mạng")
        with self.assertRaises(ota.OtaError) as cm:
            ota.fetch_latest(opener=_Bad())
        self.assertIn("Không kết nối được GitHub:", str(cm.exception))


class TestDownload(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="ota_test_")

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_download_ok(self):
        data = b"hello"
        sha = hashlib.sha256(data).hexdigest()
        dest = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        prog = []
        ota.download(GOOD_URL, dest, sha, len(data), lambda d, t: prog.append((d, t)),
                     threading.Event(), opener=_Opener(_Resp(data)))
        self.assertTrue(os.path.isfile(dest))
        self.assertFalse(os.path.exists(dest + ".part"))
        with open(dest, "rb") as f:
            self.assertEqual(f.read(), data)
        self.assertEqual(prog[-1], (len(data), len(data)))

    def test_download_bad_hash_removes(self):
        data = b"hello"
        dest = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        with self.assertRaises(ota.OtaError):
            ota.download(GOOD_URL, dest, "b" * 64, len(data), None, threading.Event(),
                         opener=_Opener(_Resp(data)))
        self.assertFalse(os.path.exists(dest))
        self.assertFalse(os.path.exists(dest + ".part"))

    def test_download_bad_size_removes(self):
        data = b"hello"
        sha = hashlib.sha256(data).hexdigest()
        dest = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        with self.assertRaises(ota.OtaError):
            ota.download(GOOD_URL, dest, sha, len(data) + 1, None, threading.Event(),
                         opener=_Opener(_Resp(data)))
        self.assertFalse(os.path.exists(dest))
        self.assertFalse(os.path.exists(dest + ".part"))

    def test_download_cancel_removes_part(self):
        data = b"x" * (512 * 1024)
        sha = hashlib.sha256(data).hexdigest()
        dest = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        cancel = threading.Event()
        seen = []

        def prog(done, total):
            seen.append(done)
            cancel.set()

        with self.assertRaises(ota.OtaCancelled):
            ota.download(GOOD_URL, dest, sha, len(data), prog, cancel,
                         opener=_Opener(_Resp(data)))
        self.assertFalse(os.path.exists(dest))
        self.assertFalse(os.path.exists(dest + ".part"))
        self.assertTrue(seen)

    def test_download_redirect_foreign_host(self):
        data = b"hello"
        sha = hashlib.sha256(data).hexdigest()
        dest = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        resp = _Resp(data, url="https://evil.example/Astryx_Setup_1.0.2.exe")
        with self.assertRaises(ota.OtaError):
            ota.download(GOOD_URL, dest, sha, len(data), None, threading.Event(),
                         opener=_Opener(resp))
        self.assertFalse(os.path.exists(dest))
        self.assertFalse(os.path.exists(dest + ".part"))

    def test_download_rejects_bad_url_and_digest(self):
        dest = os.path.join(self.dir, "x.exe")
        data = b"hello"
        sha = hashlib.sha256(data).hexdigest()
        with self.assertRaises(ota.OtaError):
            ota.download("http://github.com/x.exe", dest, sha, len(data), None, None,
                         opener=_Opener(_Resp(data)))
        with self.assertRaises(ota.OtaError):
            ota.download(GOOD_URL, dest, "", len(data), None, None,
                         opener=_Opener(_Resp(data)))
        self.assertFalse(os.path.exists(dest))


class TestCleanup(unittest.TestCase):
    def test_cleanup(self):
        d = tempfile.mkdtemp(prefix="ota_clean_")
        try:
            for n in ("Astryx_Setup_1.0.0.exe", "Astryx_Setup_1.0.1.exe",
                      "Astryx_Setup_1.0.2.exe", "Astryx_Setup_1.0.3.exe.part",
                      "install.log", "other.txt"):
                with open(os.path.join(d, n), "wb") as f:
                    f.write(b"x")
            removed = [os.path.basename(p) for p in ota.cleanup(d, "1.0.1")]
            left = sorted(os.listdir(d))
            self.assertEqual(sorted(removed),
                             ["Astryx_Setup_1.0.0.exe", "Astryx_Setup_1.0.1.exe",
                              "Astryx_Setup_1.0.3.exe.part"])
            self.assertEqual(left, ["Astryx_Setup_1.0.2.exe", "install.log", "other.txt"])
        finally:
            shutil.rmtree(d, ignore_errors=True)

    def test_cleanup_missing_dir(self):
        self.assertEqual(ota.cleanup(os.path.join(tempfile.gettempdir(), "no_such_ota_dir_xyz"), "1.0.1"), [])


class TestFillCfg(unittest.TestCase):
    def test_fill_defaults(self):
        cfg = {}
        u = ota.fill_cfg(cfg)
        self.assertEqual(u, {"auto_check": True, "skip_version": "", "last_check": 0,
                             "notified_version": ""})
        self.assertIs(cfg["update"], u)

    def test_fill_invalid(self):
        cfg = {"update": {"auto_check": "no", "skip_version": "v1.0.2", "last_check": -5,
                          "notified_version": "v1.0.1"}}
        u = ota.fill_cfg(cfg)
        self.assertIs(u["auto_check"], True)
        self.assertEqual(u["skip_version"], "1.0.2")
        self.assertEqual(u["last_check"], 0)
        self.assertEqual(u["notified_version"], "1.0.1")


class TestUpdater(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="ota_upd_")
        self.data = b"installer-bytes"
        self.sha = hashlib.sha256(self.data).hexdigest()

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def _release(self, tag="v1.0.2", digest=None):
        rel = _release(tag=tag, size=len(self.data), digest=digest or ("sha256:" + self.sha))
        return rel

    def _make(self, fetch=None, notify=None, quit_cb=None, launcher=None):
        cfg = {}
        ota.fill_cfg(cfg)
        self.logs = []
        self.saved = []

        def save():
            self.saved.append(1)

        up = ota.Updater(
            "1.0.1", cfg, save_cfg=save, log=self.logs.append, notify=notify,
            quit_cb=quit_cb, launcher=launcher or (lambda cmd: self.launch_calls.append(cmd)),
            dir_fn=lambda: self.dir, quit_delay=0.05,
            opener=_Opener(_Resp(self.data, url=GOOD_URL)),
            fetch_fn=fetch or (lambda timeout=15, opener=None: self._release()),
        )
        self.launch_calls = []
        return up, cfg

    def _wait(self, cond, timeout=3.0):
        end = time.time() + timeout
        while time.time() < end:
            if cond():
                return True
            time.sleep(0.01)
        return False

    def test_full_flow(self):
        notified = []
        quit_called = []
        up, cfg = self._make(notify=notified.append, quit_cb=lambda: quit_called.append(1))
        self.assertEqual(up.info()["state"], "idle")

        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        st = up.info()
        self.assertEqual(st["latest"], "1.0.2")
        self.assertEqual(st["tag"], "v1.0.2")
        self.assertEqual(notified, ["Astryx 1.0.2 đã có. Mở Cài đặt để cập nhật."])
        self.assertEqual(cfg["update"]["notified_version"], "1.0.2")
        self.assertGreater(cfg["update"]["last_check"], 0)
        self.assertTrue(any("Có bản cập nhật v1.0.2" in l for l in self.logs))

        # Check lai (force) khong thong bao lan 2
        up._fetch = lambda timeout=15, opener=None: self._release()
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        self.assertEqual(len(notified), 1)

        # install khi chua ready -> tu choi
        st = up.install()
        self.assertEqual(st["state"], "available")
        self.assertEqual(self.launch_calls, [])

        up.download()
        self.assertEqual(up.info()["state"], "downloading")
        self.assertTrue(self._wait(lambda: up.info()["state"] == "ready"))
        path = os.path.join(self.dir, "Astryx_Setup_1.0.2.exe")
        self.assertTrue(os.path.isfile(path))
        self.assertEqual(up.telemetry(), {"state": "ready", "latest": "1.0.2", "progress": 1.0})
        self.assertTrue(any("Đã tải xong" in l and self.sha in l for l in self.logs))

        # File bi sua -> install tu choi
        with open(path, "wb") as f:
            f.write(b"tampered")
        st = up.install()
        self.assertEqual(st["state"], "error")
        self.assertEqual(self.launch_calls, [])
        self.assertFalse(quit_called)

    def test_success_install_and_quit(self):
        quit_called = []
        up, cfg = self._make(fetch=lambda timeout=15, opener=None: self._release(),
                             quit_cb=lambda: quit_called.append(1))
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        up.download()
        self.assertTrue(self._wait(lambda: up.info()["state"] == "ready"))
        st = up.install()
        self.assertEqual(st["state"], "installing")
        self.assertEqual(len(self.launch_calls), 1)
        cmd = self.launch_calls[0]
        self.assertEqual(cmd[0], os.path.join(self.dir, "Astryx_Setup_1.0.2.exe"))
        self.assertIn("/RESTARTAPP=1", cmd)
        self.assertFalse(any(t.upper().startswith("/TASKS") for t in cmd))
        self.assertTrue(any(t.startswith('/LOG=') and t.endswith('install.log') for t in cmd))
        self.assertTrue(self._wait(lambda: bool(quit_called)))
        self.assertTrue(any("Đang chạy bộ cài" in l for l in self.logs))

    def test_launcher_error(self):
        def boom(cmd):
            raise OSError("không tạo được tiến trình")
        up, cfg = self._make(fetch=lambda timeout=15, opener=None: self._release(), launcher=boom)
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        up.download()
        self.assertTrue(self._wait(lambda: up.info()["state"] == "ready"))
        st = up.install()
        self.assertEqual(st["state"], "error")
        self.assertIn("Không chạy được bộ cài", st["error"])

    def test_skip_version_blocks_notify(self):
        notified = []
        up, cfg = self._make(notify=notified.append,
                             fetch=lambda timeout=15, opener=None: self._release())
        st = up.skip("v1.0.2")
        self.assertEqual(st["skip_version"], "1.0.2")
        self.assertEqual(cfg["update"]["skip_version"], "1.0.2")
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        self.assertEqual(notified, [])
        self.assertEqual(cfg["update"]["notified_version"], "")

    def test_set_auto(self):
        up, cfg = self._make()
        st = up.set_auto(False)
        self.assertFalse(st["auto_check"])
        self.assertFalse(cfg["update"]["auto_check"])
        self.assertFalse(up.info()["auto_check"])
        st = up.set_auto(True)
        self.assertTrue(st["auto_check"])
        self.assertTrue(cfg["update"]["auto_check"])

    def test_check_error(self):
        def fail(timeout=15, opener=None):
            raise ota.OtaError("Không kết nối được GitHub: mất mạng")
        up, cfg = self._make(fetch=fail)
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "error"))
        st = up.info()
        self.assertIn("Không kết nối được GitHub:", st["error"])
        self.assertTrue(any("Kiểm tra cập nhật lỗi" in l for l in self.logs))

    def test_check_none(self):
        up, cfg = self._make(fetch=lambda timeout=15, opener=None: self._release(tag="v1.0.1"))
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "none"))
        self.assertEqual(up.info()["error"], "")

    def test_download_requires_available(self):
        up, cfg = self._make()
        st = up.download()
        self.assertEqual(st["state"], "idle")
        st = up.cancel()
        self.assertEqual(st["state"], "idle")

    def test_cancel_download(self):
        up, cfg = self._make(fetch=lambda timeout=15, opener=None: self._release())
        up.check(force=True)
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))
        up.download()
        up.cancel()
        self.assertTrue(self._wait(lambda: up.info()["state"] != "downloading"))
        self.assertIn(up.info()["state"], ("available", "error"))

    def test_check_ignored_while_busy(self):
        gate = threading.Event()

        def slow(timeout=15, opener=None):
            gate.wait(2)
            return self._release()
        up, cfg = self._make(fetch=slow)
        up.check(force=True)
        st = up.check(force=True)
        self.assertEqual(st["state"], "checking")
        gate.set()
        self.assertTrue(self._wait(lambda: up.info()["state"] == "available"))


if __name__ == "__main__":
    unittest.main()
