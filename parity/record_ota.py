#!/usr/bin/env python3
"""Ghi mau parity OTA: chay ota.py that voi HTTP gia, thu muc tam, dong ho gia.

Cach goi: python3 parity/record_ota.py --seed N --out parity/ota.jsonl
"""

from __future__ import annotations

import sys

sys.dont_write_bytecode = True

import argparse
import copy
import hashlib
import json
import os
import random
import shutil
import tempfile
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import ota


GOOD_URL = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe"
GOOD_SHA = "a" * 64
API_URL = ota.API_URL
MAX_RELEASE_BYTES = ota.MAX_RELEASE_BYTES

_MISSING = object()


def _json_body(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def _sha(data):
    return hashlib.sha256(data).hexdigest()


def _ok(value):
    return {"ok": True, "value": value}


def _exc(e):
    return {"ok": False, "type": type(e).__name__, "message": str(e)}


def _resp(obj=_MISSING, *, chunks=None, status=200, final_url=None,
          open_error=None, gate=None):
    if chunks is None:
        body = b"{}" if obj is _MISSING else _json_body(obj)
        chunks = [body.hex()]
    return {
        "open_error": open_error,
        "gate": gate,
        "status": int(status),
        "final_url": final_url,
        "chunks": chunks,
    }


def _resp_data(data, *, chunks=None, status=200, final_url=None,
               open_error=None, gate=None):
    if chunks is None:
        chunks = [data.hex()]
    return _resp(chunks=chunks, status=status, final_url=final_url,
                 open_error=open_error, gate=gate)


class _ChunkReader:
    def __init__(self, chunks):
        self._chunks = list(chunks or [])
        self._i = 0
        self._buf = b""

    def _next(self):
        c = self._chunks[self._i]
        self._i += 1
        if isinstance(c, str):
            return bytes.fromhex(c)
        if isinstance(c, dict):
            pat = bytes.fromhex(str(c.get("repeat_hex", "")))
            cnt = int(c.get("count", 0))
            if not pat or cnt <= 0:
                return b""
            return pat * cnt
        raise TypeError("chunk không hợp lệ")

    def read(self, n=-1):
        while not self._buf and self._i < len(self._chunks):
            self._buf = self._next()
        if not self._buf:
            return b""
        if n is None or n < 0:
            out, self._buf = self._buf, b""
            return out
        out, self._buf = self._buf[:n], self._buf[n:]
        return out


class _FakeResponse:
    def __init__(self, spec, default_url):
        self._url = default_url if spec.get("final_url") is None else spec.get("final_url")
        self.status = spec.get("status", 200)
        self._reader = _ChunkReader(spec.get("chunks") or [])

    def geturl(self):
        return self._url

    def getcode(self):
        return self.status

    def read(self, n=-1):
        return self._reader.read(n)

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


class _FakeOpener:
    def __init__(self, specs, gates=None, requests=None):
        self._specs = list(specs)
        self._idx = 0
        self._gates = gates if gates is not None else {}
        self.requests = requests if requests is not None else []

    def open(self, req, timeout=None):
        headers = {str(k).lower(): v for k, v in req.headers.items()}
        self.requests.append({
            "url": req.full_url,
            "method": req.get_method(),
            "headers": headers,
            "timeout": timeout,
        })
        if self._idx >= len(self._specs):
            raise OSError("hết phản hồi HTTP giả")
        spec = self._specs[self._idx]
        self._idx += 1
        gate = spec.get("gate")
        if gate is not None:
            ev = self._gates.setdefault(gate, threading.Event())
            ev.wait(5.0)
        if spec.get("open_error") is not None:
            raise OSError(str(spec.get("open_error")))
        return _FakeResponse(spec, req.full_url)

    def __call__(self, req, timeout=None):
        return self.open(req, timeout)


def _asset(name, size=5, url=GOOD_URL, digest="sha256:" + GOOD_SHA):
    a = {"name": name, "size": size, "browser_download_url": url}
    if digest is not None:
        a["digest"] = digest
    return a


def _release(tag="v1.0.2", version="1.0.2", assets=_MISSING, name=None,
             body="Ghi chú phát hành", html_url=None,
             published_at="2026-12-20T00:00:00Z"):
    rel = {
        "tag_name": tag,
        "name": name if name is not None else f"Astryx {version}",
        "body": body,
        "html_url": html_url if html_url is not None
        else "https://github.com/thongkvq/Astryx/releases/tag/" + tag,
        "published_at": published_at,
    }
    if assets is not _MISSING:
        rel["assets"] = assets
    return rel


def _fixed_release(tag="v1.0.2", name=None, digest="sha256:" + GOOD_SHA,
                   url=GOOD_URL, size=5, asset_name=None):
    ver = tag.lstrip("v")
    asset = {
        "name": asset_name or f"Astryx_Setup_{ver}.exe",
        "size": size,
        "browser_download_url": url,
    }
    if digest is not None:
        asset["digest"] = digest
    return {
        "tag_name": tag,
        "name": name or f"Astryx {ver}",
        "body": "Ghi chú phát hành",
        "html_url": "https://github.com/thongkvq/Astryx/releases/tag/" + tag,
        "published_at": "2026-12-20T00:00:00Z",
        "assets": [asset],
    }


# ------------------------------------------------------------ ham thuan --
def rec_parse_version(args):
    try:
        return _ok(list(ota.parse_version(args["tag"])))
    except Exception as e:
        return _exc(e)


def rec_is_newer(args):
    try:
        return _ok(ota.is_newer(args["latest"], args["current"]))
    except Exception as e:
        return _exc(e)


def rec_pick_asset(args):
    try:
        return _ok(ota.pick_asset(args["release"], args["version"]))
    except Exception as e:
        return _exc(e)


def rec_parse_digest(args):
    try:
        return _ok(ota.parse_digest(args["asset"]))
    except Exception as e:
        return _exc(e)


def rec_allowed_url(args):
    try:
        return _ok(ota.allowed_url(args["url"]))
    except Exception as e:
        return _exc(e)


def rec_summarize_release(args):
    try:
        return _ok(ota.summarize_release(args["release"], args["current"]))
    except Exception as e:
        return _exc(e)


def rec_install_command(args):
    try:
        return _ok(list(ota.install_command(args["path"], args["log"])))
    except Exception as e:
        return _exc(e)


def rec_fill_cfg(args):
    cfg = copy.deepcopy(args["cfg"])
    try:
        u = ota.fill_cfg(cfg)
        return {"ok": True, "value": u, "cfg": cfg}
    except Exception as e:
        return _exc(e)


def rec_updates_dir(args):
    base = tempfile.mkdtemp(prefix="ota_ud_")
    old = {k: os.environ.get(k) for k in ("LOCALAPPDATA", "HOME")}
    try:
        a = os.path.join(base, "a")
        h = os.path.join(base, "h")
        os.makedirs(a)
        os.makedirs(h)
        mode = args.get("localappdata")
        if mode == "set":
            os.environ["LOCALAPPDATA"] = a
        elif mode == "empty":
            os.environ["LOCALAPPDATA"] = ""
        elif mode == "unset":
            os.environ.pop("LOCALAPPDATA", None)
        else:
            raise ValueError("mode localappdata không hợp lệ: %r" % (mode,))
        if args.get("home", "set") != "set":
            raise ValueError("mode home không hợp lệ")
        os.environ["HOME"] = h
        d = ota.updates_dir()
        return {
            "ok": True,
            "value": os.path.relpath(d, base).replace(os.sep, "/"),
            "exists": os.path.isdir(d),
        }
    except Exception as e:
        return _exc(e)
    finally:
        for k, v in old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        shutil.rmtree(base, ignore_errors=True)


def rec_cleanup(args):
    td = tempfile.mkdtemp(prefix="ota_clean_")
    try:
        for ent in args["entries"]:
            p = os.path.join(td, ent["name"])
            parent = os.path.dirname(p)
            if parent:
                os.makedirs(parent, exist_ok=True)
            if ent["kind"] == "dir":
                os.makedirs(p, exist_ok=True)
            else:
                with open(p, "wb"):
                    pass
        removed = ota.cleanup(td, args["current"])
        return {
            "ok": True,
            "value": {
                "removed": sorted(os.path.basename(p) for p in removed),
                "left": sorted(os.listdir(td)),
            },
        }
    except Exception as e:
        msg = str(e).replace(td, "{DIR}")
        return {"ok": False, "type": type(e).__name__, "message": msg}
    finally:
        shutil.rmtree(td, ignore_errors=True)


def rec_fetch_latest(args):
    opener = _FakeOpener([args["response"]])
    try:
        val = ota.fetch_latest(timeout=args["timeout"], opener=opener)
        return {"ok": True, "value": val, "requests": opener.requests}
    except Exception as e:
        return {
            "ok": False,
            "type": type(e).__name__,
            "message": str(e),
            "requests": opener.requests,
        }


def rec_download(args):
    td = tempfile.mkdtemp(prefix="ota_dl_")
    try:
        dest = os.path.join(td, args["dest"])
        cancel = threading.Event()
        if args.get("initial_cancel"):
            cancel.set()
        progress = []
        cancel_after = args.get("cancel_after")
        nbytes = None
        if isinstance(cancel_after, str) and cancel_after.startswith("bytes:"):
            try:
                nbytes = int(cancel_after.split(":", 1)[1])
            except ValueError:
                nbytes = None

        def cb(done, total):
            progress.append([done, total])
            if cancel_after == "initial" and done == 0:
                cancel.set()
            elif cancel_after == "first_data" and done > 0:
                cancel.set()
            elif nbytes is not None and done >= nbytes:
                cancel.set()

        use_cb = bool(args.get("progress")) or cancel_after is not None
        opener = _FakeOpener([args["response"]])
        try:
            val = ota.download(
                args["url"], dest, args["sha256"], args["size"],
                cb if use_cb else None, cancel, opener=opener,
            )
            with open(dest, "rb") as f:
                digest = _sha(f.read())
            return {
                "ok": True,
                "value": os.path.basename(dest),
                "dest_sha256": digest,
                "files": sorted(os.listdir(td)),
                "progress": progress,
                "requests": opener.requests,
            }
        except Exception as e:
            msg = str(e).replace(td, "{DIR}")
            return {
                "ok": False,
                "type": type(e).__name__,
                "message": msg,
                "files": sorted(os.listdir(td)),
                "progress": progress,
                "requests": opener.requests,
            }
    finally:
        shutil.rmtree(td, ignore_errors=True)


# --------------------------------------------------------------- updater --
def _norm_path(s, updir):
    return str(s).replace(updir, "{DIR}")


def _wait_until(cond, timeout):
    end = time.monotonic() + float(timeout)
    while True:
        if cond():
            return True
        if time.monotonic() >= end:
            return False
        time.sleep(0.002)


def rec_updater(args):
    base = tempfile.mkdtemp(prefix="ota_up_")
    updir = os.path.join(base, "updates")
    os.makedirs(updir)
    try:
        cfg = copy.deepcopy(args["cfg"])
        clock_holder = [float(args["clock"])]
        logs = []
        notifies = []
        saves = []
        quits = []
        launches = []
        gates = {}
        opener = _FakeOpener(list(args.get("http") or []), gates=gates)
        launcher_error = args.get("launcher_error")

        def save_cfg():
            saves.append(1)

        def log(msg):
            logs.append(str(msg))

        def notify(msg):
            notifies.append(str(msg))

        def quit_fn():
            quits.append(1)

        def launcher(cmd):
            launches.append([_norm_path(p, updir) for p in cmd])
            if launcher_error is not None:
                raise OSError(launcher_error)
            return None

        up = ota.Updater(
            args["current"], cfg, save_cfg=save_cfg, log=log, notify=notify,
            quit_cb=quit_fn, launcher=launcher, opener=opener,
            dir_fn=lambda: updir, clock=lambda: clock_holder[0],
            quit_delay=float(args["quit_delay"]),
        )
        steps = []
        for op in args["ops"]:
            kind = op["op"]
            if kind == "info":
                steps.append({"op": "info", "value": up.info()})
            elif kind == "telemetry":
                steps.append({"op": "telemetry", "value": up.telemetry()})
            elif kind == "check":
                steps.append({"op": "check", "value": up.check(force=bool(op.get("force", False)))})
            elif kind == "download":
                steps.append({"op": "download", "value": up.download()})
            elif kind == "cancel":
                steps.append({"op": "cancel", "value": up.cancel()})
            elif kind == "install":
                steps.append({"op": "install", "value": up.install()})
            elif kind == "set_auto":
                steps.append({"op": "set_auto", "value": up.set_auto(bool(op["on"]))})
            elif kind == "skip":
                steps.append({"op": "skip", "value": up.skip(op["version"])})
            elif kind == "release":
                gates.setdefault(op["gate"], threading.Event()).set()
            elif kind == "set_clock":
                clock_holder[0] = float(op["value"])
            elif kind == "wait_state":
                states = set(op["states"])
                timeout = float(op.get("timeout", 3.0))
                if not _wait_until(lambda: up.info()["state"] in states, timeout):
                    raise RuntimeError("wait_state timeout: %r" % (op["states"],))
                steps.append({"op": "wait_state", "ok": True})
            elif kind == "wait_quit":
                want = int(op.get("count", 1))
                timeout = float(op.get("timeout", 3.0))
                if not _wait_until(lambda: len(quits) >= want, timeout):
                    raise RuntimeError("wait_quit timeout: %r" % (want,))
                steps.append({"op": "wait_quit", "ok": True})
            elif kind == "wait_idle":
                timeout = float(op.get("timeout", 3.0))

                def idle():
                    if up.info()["state"] in ("checking", "downloading", "installing"):
                        return False
                    for t in threading.enumerate():
                        if t.name in ("OtaCheck", "OtaDownload") and t.is_alive():
                            return False
                    return True

                if not _wait_until(idle, timeout):
                    raise RuntimeError("wait_idle timeout")
                steps.append({"op": "wait_idle", "ok": True})
            elif kind == "wait_requests":
                want = int(op.get("count", 1))
                timeout = float(op.get("timeout", 3.0))
                if not _wait_until(lambda: len(opener.requests) >= want, timeout):
                    raise RuntimeError("wait_requests timeout: %r" % (want,))
                steps.append({"op": "wait_requests", "ok": True})
            elif kind == "remove_file":
                p = os.path.join(updir, op["name"])
                if os.path.isfile(p):
                    os.remove(p)
            elif kind == "tamper_file":
                p = os.path.join(updir, op["name"])
                with open(p, "wb") as f:
                    f.write(bytes.fromhex(op["content_hex"]))
            else:
                raise ValueError("op không hỗ trợ: %r" % (kind,))

        up.stop()
        final = {
            "info": up.info(),
            "telemetry": up.telemetry(),
            "cfg": cfg,
            "logs": [_norm_path(x, updir) for x in logs],
            "notifies": list(notifies),
            "saves": len(saves),
            "launches": launches,
            "quits": len(quits),
            "files": sorted(os.listdir(updir)),
        }
        return {"steps": steps, "final": final, "requests": opener.requests}
    finally:
        shutil.rmtree(base, ignore_errors=True)


# ------------------------------------------------------------- ca co dinh --
def _line(fn, args):
    if fn == "parse_version":
        out = rec_parse_version(args)
    elif fn == "is_newer":
        out = rec_is_newer(args)
    elif fn == "pick_asset":
        out = rec_pick_asset(args)
    elif fn == "parse_digest":
        out = rec_parse_digest(args)
    elif fn == "allowed_url":
        out = rec_allowed_url(args)
    elif fn == "summarize_release":
        out = rec_summarize_release(args)
    elif fn == "install_command":
        out = rec_install_command(args)
    elif fn == "fill_cfg":
        out = rec_fill_cfg(args)
    elif fn == "updates_dir":
        out = rec_updates_dir(args)
    elif fn == "cleanup":
        out = rec_cleanup(args)
    elif fn == "fetch_latest":
        out = rec_fetch_latest(args)
    elif fn == "download":
        out = rec_download(args)
    elif fn == "updater":
        out = rec_updater(args)
    else:
        raise ValueError("fn không hỗ trợ: %r" % (fn,))
    return {"fn": fn, "args": args, "out": out}


def _fixed_updater_flow(data, gated_data=True):
    rel = _fixed_release()
    asset = rel["assets"][0]
    asset["size"] = len(data)
    asset["digest"] = "sha256:" + _sha(data)
    check = _resp(rel)
    dl = _resp_data(data, gate="dl" if gated_data else None)
    ops = [
        {"op": "check", "force": True},
        {"op": "wait_state", "states": ["available"], "timeout": 3.0},
        {"op": "wait_idle", "timeout": 3.0},
        {"op": "download"},
    ]
    if gated_data:
        ops.append({"op": "release", "gate": "dl"})
    ops += [
        {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
        {"op": "wait_idle", "timeout": 3.0},
    ]
    return check, dl, ops


def fixed_cases():
    cases = []
    add = lambda fn, args: cases.append(_line(fn, args))

    # parse_version
    for tag in ("v1.2.3", "1.2.3", "v1.2", "v1.2.3-beta", "", None):
        add("parse_version", {"tag": tag})

    # is_newer
    for latest, current in (
        ("v1.0.10", "v1.0.9"),
        ("1.0.10", "1.0.9"),
        ([1, 2, 0], "1.1.9"),
        ("v1.0.2", "v1.0.2"),
        ("v1.0.1", "v1.0.2"),
        ("v1.2", "v1.0.0"),
    ):
        add("is_newer", {"latest": latest, "current": current})

    # pick_asset
    rel = _fixed_release()
    add("pick_asset", {"release": rel, "version": "1.0.2"})
    add("pick_asset", {"release": rel, "version": "1.0.3"})
    add("pick_asset", {"release": _fixed_release(asset_name="Other_Setup_1.0.2.exe"),
                       "version": "1.0.2"})
    add("pick_asset", {"release": {"tag_name": "v1.0.2"}, "version": "bad"})

    # parse_digest
    for asset in (
        {"digest": "sha256:" + GOOD_SHA},
        {"digest": "SHA256:" + GOOD_SHA.upper()},
        {"digest": "md5:" + GOOD_SHA},
        None,
    ):
        add("parse_digest", {"asset": asset})

    # allowed_url
    for url in (
        GOOD_URL,
        "https://api.github.com/repos/thongkvq/Astryx/releases/latest",
        "https://objects.githubusercontent.com/x.exe",
        "https://release-assets.githubusercontent.com/x.exe",
        "http://github.com/x.exe",
        "https://evil.example/x.exe",
        "https://github.com.evil.example/x.exe",
        "file:///C:/x.exe",
        "",
    ):
        add("allowed_url", {"url": url})

    # summarize_release
    add("summarize_release", {"release": _fixed_release(), "current": "1.0.1"})
    rel_long = _fixed_release()
    rel_long["body"] = "x" * 5000
    add("summarize_release", {"release": rel_long, "current": "1.0.1"})
    add("summarize_release", {"release": _fixed_release(tag="v1.0.1"), "current": "1.0.1"})
    add("summarize_release", {"release": _fixed_release(tag="v1.0.0"), "current": "1.0.1"})
    add("summarize_release", {"release": _fixed_release(tag="v1.2"), "current": "1.0.1"})
    add("summarize_release",
        {"release": _fixed_release(asset_name="Wrong_Setup_1.0.2.exe"), "current": "1.0.1"})
    add("summarize_release",
        {"release": _fixed_release(digest=None), "current": "1.0.1"})
    add("summarize_release",
        {"release": _fixed_release(url="http://github.com/x/Astryx_Setup_1.0.2.exe"),
         "current": "1.0.1"})

    # install_command
    add("install_command", {"path": r"C:\x\Astryx_Setup_1.0.2.exe",
                            "log": r"C:\u\install.log"})
    add("install_command", {"path": r"C:\a b\Astryx_Setup_1.0.2.exe",
                            "log": r"C:\a b\install.log"})

    # fill_cfg
    add("fill_cfg", {"cfg": {}})
    add("fill_cfg", {"cfg": {"update": {
        "auto_check": "no", "skip_version": "v1.0.2",
        "last_check": -5, "notified_version": "v1.0.1"}}})

    # cleanup
    add("cleanup", {"current": "1.0.1", "entries": [
        {"name": "Astryx_Setup_1.0.0.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.1.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.2.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.3.exe.part", "kind": "file"},
        {"name": "install.log", "kind": "file"},
        {"name": "other.txt", "kind": "file"},
    ]})
    add("cleanup", {"current": "1.0.1", "entries": []})

    # updates_dir
    for mode in ("set", "empty", "unset"):
        add("updates_dir", {"localappdata": mode, "home": "set"})

    # fetch_latest
    body = _json_body(_fixed_release())
    add("fetch_latest", {"timeout": 7, "response": _resp(chunks=[body.hex()])})
    add("fetch_latest", {"timeout": 15, "response": _resp(
        chunks=[b"{}".hex()], open_error="mất mạng")})
    add("fetch_latest", {"timeout": 15, "response": _resp(
        chunks=[b"{}".hex()], status=404)})
    add("fetch_latest", {"timeout": 15, "response": _resp(obj=[1, 2, 3])})

    # download
    data = b"hello"
    sha = _sha(data)
    add("download", {
        "url": GOOD_URL, "sha256": sha, "size": len(data),
        "dest": "Astryx_Setup_1.0.2.exe", "initial_cancel": False,
        "cancel_after": None, "progress": True,
        "response": _resp_data(data),
    })
    add("download", {
        "url": GOOD_URL, "sha256": "b" * 64, "size": len(data),
        "dest": "Astryx_Setup_1.0.2.exe", "initial_cancel": False,
        "cancel_after": None, "progress": False,
        "response": _resp_data(data),
    })
    add("download", {
        "url": GOOD_URL, "sha256": sha, "size": len(data) + 1,
        "dest": "Astryx_Setup_1.0.2.exe", "initial_cancel": False,
        "cancel_after": None, "progress": False,
        "response": _resp_data(data),
    })
    big = b"x" * (512 * 1024)
    add("download", {
        "url": GOOD_URL, "sha256": _sha(big), "size": len(big),
        "dest": "Astryx_Setup_1.0.2.exe", "initial_cancel": False,
        "cancel_after": "initial", "progress": False,
        "response": _resp_data(big, chunks=[{"repeat_hex": "78", "count": len(big)}]),
    })
    add("download", {
        "url": GOOD_URL, "sha256": sha, "size": len(data),
        "dest": "Astryx_Setup_1.0.2.exe", "initial_cancel": False,
        "cancel_after": None, "progress": False,
        "response": _resp_data(data, final_url="https://evil.example/Astryx_Setup_1.0.2.exe"),
    })

    # updater
    inst = b"installer-bytes"
    inst_sha = _sha(inst)

    # full flow (khong tamper)
    check_rel = _fixed_release()
    check_rel["assets"][0]["size"] = len(inst)
    check_rel["assets"][0]["digest"] = "sha256:" + inst_sha
    check = _resp(check_rel)
    dl = _resp_data(inst, gate="dl")
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [check, check, dl],
        "ops": [
            {"op": "info"},
            {"op": "check", "force": True},
            {"op": "wait_state", "states": ["available"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "check", "force": True},
            {"op": "wait_state", "states": ["available"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "install"},
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
            {"op": "install"},
            {"op": "wait_quit", "count": 1, "timeout": 3.0},
        ],
    })

    # success install + quit
    check, dl, ops = _fixed_updater_flow(inst)
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [check, dl], "ops": ops + [{"op": "info"}, {"op": "install"},
                                           {"op": "wait_quit", "count": 1, "timeout": 3.0}],
    })

    # launcher error
    check, dl, ops = _fixed_updater_flow(inst)
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [check, dl],
        "ops": ops + [{"op": "install"}, {"op": "wait_idle", "timeout": 3.0},
                      {"op": "info"}],
        "launcher_error": "không tạo được tiến trình",
    })

    # skip version blocks notify
    check, dl, ops = _fixed_updater_flow(inst)
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [check],
        "ops": [{"op": "skip", "version": "v1.0.2"},
                {"op": "check", "force": True},
                {"op": "wait_state", "states": ["available"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "info"}],
    })

    # set auto
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [],
        "ops": [{"op": "info"}, {"op": "set_auto", "on": False},
                {"op": "info"}, {"op": "set_auto", "on": True},
                {"op": "info"}],
    })

    # check error
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(open_error="mất mạng")],
        "ops": [{"op": "check", "force": True},
                {"op": "wait_state", "states": ["error"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "info"}],
    })

    # check none
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(_fixed_release(tag="v1.0.1"))],
        "ops": [{"op": "check", "force": True},
                {"op": "wait_state", "states": ["none"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "telemetry"}, {"op": "info"}],
    })

    # download requires available
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [],
        "ops": [{"op": "info"}, {"op": "download"}, {"op": "cancel"},
                {"op": "install"}],
    })

    # cancel download
    check_rel = _fixed_release()
    check_rel["assets"][0]["size"] = len(big)
    check_rel["assets"][0]["digest"] = "sha256:" + _sha(big)
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(check_rel), _resp_data(
            big, chunks=[{"repeat_hex": "78", "count": len(big)}], gate="dl")],
        "ops": [{"op": "check", "force": True},
                {"op": "wait_state", "states": ["available"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "download"},
                {"op": "wait_requests", "count": 2, "timeout": 3.0},
                {"op": "cancel"},
                {"op": "release", "gate": "dl"},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "info"}],
    })

    # check ignored while busy
    add("updater", {
        "current": "1.0.1", "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(_fixed_release(), gate="chk")],
        "ops": [{"op": "check", "force": True},
                {"op": "check", "force": True},
                {"op": "release", "gate": "chk"},
                {"op": "wait_state", "states": ["available"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0}],
    })
    return cases


# ------------------------------------------------------------- ca sinh --
def _rand_ver(rng):
    return "%d.%d.%d" % (rng.randint(0, 9), rng.randint(0, 9), rng.randint(0, 9))


def _newer_versions(rng):
    maj = rng.randint(2, 9)
    minu = rng.randint(0, 9)
    pat = rng.randint(1, 12)
    latest = "%d.%d.%d" % (maj, minu, pat)
    if rng.random() < 0.5:
        cur = (maj, minu, pat - 1)
    elif minu > 0:
        cur = (maj, minu - 1, rng.randint(0, 15))
    else:
        cur = (maj - 1, rng.randint(0, 9), rng.randint(0, 15))
    return latest, "%d.%d.%d" % cur


def _rand_hex(rng, n=64):
    return "".join(rng.choice("0123456789abcdef") for _ in range(n))


def _rand_data(rng, lo=5, hi=14):
    return bytes(rng.randrange(256) for _ in range(rng.randint(lo, hi)))


def _split_chunks(rng, data):
    if len(data) < 2 or rng.random() < 0.25:
        return [data.hex()]
    k = rng.randint(1, len(data) - 1)
    return [data[:k].hex(), data[k:].hex()]


def _gen_release(tag, version, asset=None, *, include_assets=True, body="Ghi chú phát hành"):
    rel = _release(tag, version, body=body)
    if include_assets:
        rel["assets"] = [asset if asset is not None else _asset(f"Astryx_Setup_{version}.exe")]
    return rel


def _gen_asset(version, rng=None, *, name=None, url=None, size=5, digest=None):
    if name is None:
        name = f"Astryx_Setup_{version}.exe"
    if url is None:
        url = f"https://github.com/thongkvq/Astryx/releases/download/v{version}/{name}"
    if digest is None:
        digest = "sha256:" + (_rand_hex(rng) if rng is not None else GOOD_SHA)
    return _asset(name, size=size, url=url, digest=digest)


def generated_cases(seed):
    rng = random.Random(seed)
    cases = []
    add = lambda fn, args: cases.append(_line(fn, args))

    # --- parse_version: 15 ---
    for i in range(5):
        a, b, c = rng.randint(0, 30), rng.randint(0, 30), rng.randint(0, 99)
        v = f"{a}.{b}.{c}"
        tmpl = rng.choice(["v{v}", "V{v}", "{v}", "  v{v}  ", " {v} "])
        add("parse_version", {"tag": tmpl.format(v=v)})
    bad_tags = [
        f"v{rng.randint(0, 9)}.{rng.randint(0, 9)}",
        f"v{rng.randint(0, 9)}.{rng.randint(0, 9)}.{rng.randint(0, 9)}.1",
        f"v{rng.randint(0, 9)}.{rng.randint(0, 9)}.{rng.randint(0, 9)}-beta",
        rng.choice(["abc", "v", "vv1.2.3", "1.2.x", "v1..3", "version1.2.3"]),
        rng.choice(["", "   ", "  v1.2  ", "-1.2.3", "v1.2.3+build"]),
        rng.choice(["1.2", "1.2.3.4", "v1.2.", ".1.2.3"]),
    ]
    for tag in bad_tags:
        add("parse_version", {"tag": tag})
    for tag in (None, rng.randint(0, 999), rng.choice([True, False]),
                [f"v{rng.randint(0, 9)}.{rng.randint(0, 9)}.{rng.randint(0, 9)}"]):
        add("parse_version", {"tag": tag})

    # --- is_newer: 10 ---
    def _vtuple_str(t):
        return "%d.%d.%d" % t

    for i in range(2):
        m, n, p = rng.randint(1, 9), rng.randint(0, 9), rng.randint(2, 20)
        hi = (m, n, p)
        lo = (m, n, p - 1)
        if i == 0:
            add("is_newer", {"latest": "v" + _vtuple_str(hi), "current": "v" + _vtuple_str(lo)})
        else:
            add("is_newer", {"latest": _vtuple_str(hi), "current": _vtuple_str(lo)})
    m, n, p = rng.randint(2, 9), rng.randint(1, 9), rng.randint(1, 9)
    add("is_newer", {"latest": [m, n, p], "current": f"{m}.{n - 1}.{p + 5}"})
    add("is_newer", {"latest": f"{m}.{n}.{p + 3}", "current": [m, n, p]})
    add("is_newer", {"latest": [m, n + 1], "current": [m, n]})
    add("is_newer", {"latest": f"{m}.{n}.{p}", "current": f"v{m}.{n}.{p}"})
    add("is_newer", {"latest": f"{m}.{n}.{p - 1}", "current": f"v{m}.{n}.{p}"})
    add("is_newer", {"latest": rng.choice(["v1.2", "abc", "", "v1.2.3-beta"]),
                     "current": f"{m}.{n}.{p}"})
    add("is_newer", {"latest": f"{m}.{n}.{p}", "current": rng.choice(["v1", "bad", ""])})
    add("is_newer", {"latest": rng.choice([None, {"v": 1}, [1, "x"]]),
                     "current": f"{m}.{n}.{p}"})

    # --- pick_asset: 12 ---
    m, n, p = rng.randint(1, 9), rng.randint(0, 9), rng.randint(0, 20)
    ver = f"{m}.{n}.{p}"
    other = f"{m}.{n}.{p + 1}"
    a1 = _gen_asset(ver, rng, name=f"Astryx_Setup_{ver}.exe", digest="sha256:" + _rand_hex(rng))
    rel = _gen_release(f"v{ver}", ver, a1)
    add("pick_asset", {"release": rel, "version": ver})
    add("pick_asset", {"release": rel, "version": "v" + ver})
    add("pick_asset", {"release": rel, "version": [m, n, p]})
    add("pick_asset", {"release": _gen_release(f"v{ver}", ver,
                                               _gen_asset(ver, rng, name=f"Astryx_Setup_{other}.exe")),
                       "version": ver})
    first = _gen_asset(ver, rng, digest="sha256:" + _rand_hex(rng), size=rng.randint(1, 99))
    second = _gen_asset(ver, rng, digest="sha256:" + _rand_hex(rng), size=rng.randint(100, 199))
    add("pick_asset", {"release": _gen_release(f"v{ver}", ver, first), "version": ver})
    # trung ten: sua asset dau thanh ban khac de phan biet
    rel_dup = _gen_release(f"v{ver}", ver, first)
    rel_dup["assets"] = [first, second, _gen_asset(other, rng)]
    add("pick_asset", {"release": rel_dup, "version": ver})
    rel_missing = _gen_release(f"v{ver}", ver, include_assets=False)
    add("pick_asset", {"release": rel_missing, "version": ver})
    for assets in (None, "Astryx_Setup_%s.exe" % ver, {"Astryx_Setup_%s.exe" % ver: a1}):
        add("pick_asset", {"release": _release(tag=f"v{ver}", version=ver, assets=assets),
                           "version": ver})
    add("pick_asset", {"release": _release(tag=f"v{ver}", version=ver,
                                           assets=["junk", None, a1]), "version": ver})
    add("pick_asset", {"release": _release(tag=f"v{ver}", version=ver,
                                           assets=["junk", None, 5]), "version": ver})
    add("pick_asset", {"release": rel, "version": rng.choice(
        [f"{m}.{n}", "bad", None, 12, [m, n, "x"]])})

    # --- parse_digest: 12 ---
    h = _rand_hex(rng)
    digest_cases = [
        {"digest": "sha256:" + h},
        {"digest": "SHA256:" + h.upper()},
        {"digest": f"  sha256 :  {h}  "},
        {"digest": "md5:" + h},
        {"digest": "sha256" + h},
        {"digest": "sha256:" + h + ":extra"},
        {"digest": "sha256:" + h[:63]},
        {"digest": "sha256:" + h + "0"},
        {"digest": "sha256:" + h[:10] + "z" + h[11:]},
        {"digest": None},
        {},
        rng.choice([None, [], "sha256:" + h, 5]),
    ]
    for asset in digest_cases:
        add("parse_digest", {"asset": asset})

    # --- allowed_url: 28 ---
    slug = "releases/download/v%d.%d.%d/Astryx_Setup_%d.%d.%d.exe" % (
        rng.randint(1, 9), rng.randint(0, 9), rng.randint(0, 20),
        rng.randint(1, 9), rng.randint(0, 9), rng.randint(0, 20))
    urls = [
        f"https://user@github.com/{slug}",
        f"https://user:pass@github.com/{slug}",
        f"https://@github.com/{slug}",
        f"https://:@github.com/{slug}",
        f"https://github.com:443/{slug}",
        f"https://api.github.com:8443/repos/x/{slug}?x=1",
        f"HTTPS://GITHUB.COM/{slug}",
        f"https://Api.GitHub.Com/{slug}",
        f"https://github.com./{slug}",
        f"https://api.github.com../{slug}",
        f"http://github.com/{slug}",
        f"HTTP://github.com/{slug}",
        f"https://github.com.evil.example/{slug}",
        f"https://evilgithub.com/{slug}",
        f"https://api.github.com.evil.test/{slug}",
        f"https://github.co/{slug}",
        f"https://sub.github.com/{slug}",
        f"https://raw.githubusercontent.com/{slug}",
        f"https://objects.githubusercontent.com/{slug}",
        f"https://release-assets.githubusercontent.com/{slug}",
        f"https://github.com\\@evil.example/{slug}",
        f"//github.com/{slug}",
        f"https:///github.com/{slug}",
        f"https://github.com/{slug}?next=https://evil.example#frag",
        f"ftp://github.com/{slug}",
        f"https:github.com/{slug}",
        f"https://github.com//{slug}",
        None,
    ]
    for url in urls:
        add("allowed_url", {"url": url})

    # --- summarize_release: 21 ---
    latest, current = _newer_versions(rng)
    ltag = "v" + latest
    asset_name = f"Astryx_Setup_{latest}.exe"
    good_url = f"https://github.com/thongkvq/Astryx/releases/download/{ltag}/{asset_name}"
    good_digest = "sha256:" + _rand_hex(rng)
    good_size = rng.randint(1, 200000)

    def sr(rel, cur=current):
        add("summarize_release", {"release": rel, "current": cur})

    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(f"Other_Setup_{latest}.exe", size=good_size,
                                         url=good_url, digest=good_digest)))
    sr(_release(tag=ltag, version=latest, body="Ghi chú phát hành"))
    bad_first = _asset(asset_name, size=good_size,
                       url="https://evil.example/" + asset_name, digest="sha256:" + _rand_hex(rng))
    good_second = _asset(asset_name, size=good_size, url=good_url, digest=good_digest)
    sr(_release(tag=ltag, version=latest, assets=[bad_first, good_second]))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest=None)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest="md5:" + _rand_hex(rng))))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size,
                                         url="http://github.com/x/" + asset_name,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size,
                                         url="https://evil.example/" + asset_name,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size="abc", url=good_url,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=None, url=good_url,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size="7", url=good_url,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=4.9, url=good_url,
                                         digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest=good_digest), body="y" * 4500))
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest=good_digest), body=None))
    sr(_gen_release(f"v{latest.rsplit('.', 1)[0]}", latest,
                    _asset(asset_name, size=good_size, url=good_url, digest=good_digest)))
    no_tag = _release(tag=" ", version=latest,
                      assets=[_asset(asset_name, size=good_size, url=good_url,
                                     digest=good_digest)])
    no_tag["tag_name"] = None
    sr(no_tag)
    sr(_gen_release(" V" + latest + " ", latest,
                    _asset(asset_name, size=good_size, url=good_url, digest=good_digest)))
    sr(_gen_release(ltag, latest, _asset(f"Wrong_Setup_{latest}.exe", size=good_size,
                                         url="https://evil.example/x", digest="bad")), cur=latest)
    sr(_gen_release("v" + current, current,
                    _asset(f"Astryx_Setup_{current}.exe", size=good_size, url=good_url,
                           digest=good_digest)), cur=latest)
    sr(_gen_release(ltag, latest, _asset(asset_name, size=good_size, url=good_url,
                                         digest=good_digest)),
       cur=rng.choice([f"{latest.rsplit('.', 1)[0]}", "v1.2", "bad"]))
    sr(rng.choice([None, "release", 7, [1, 2, 3]]))

    # --- fill_cfg: 8 ---
    add("fill_cfg", {"cfg": {}})
    extra = {"theme": rng.choice(["dark", "light"]), "volume": rng.randint(0, 100)}
    add("fill_cfg", {"cfg": extra})
    add("fill_cfg", {"cfg": {"update": None}})
    add("fill_cfg", {"cfg": {"update": "bad"}})
    good_cfg = {"update": {
        "auto_check": False, "skip_version": "v" + _rand_ver(rng),
        "last_check": rng.randint(1, 10000),
        "notified_version": "V" + _rand_ver(rng)}}
    add("fill_cfg", {"cfg": good_cfg})
    add("fill_cfg", {"cfg": {"update": {
        "auto_check": rng.choice([0, "yes", None]),
        "skip_version": rng.choice([123, None, ["v1.0.0"]]),
        "last_check": str(rng.randint(1, 5000)),
        "notified_version": rng.choice([False, 7, ["1.2.3"]]),
    }}})
    add("fill_cfg", {"cfg": {"update": {
        "last_check": -rng.randint(1, 100),
        "skip_version": f"  v{rng.randint(0, 9)}.{rng.randint(0, 9)}.{rng.randint(0, 9)} ",
        "extra": "keep",
    }}})
    add("fill_cfg", {"cfg": {"update": {
        "auto_check": True, "last_check": True,
        "notified_version": "v" + _rand_ver(rng),
    }}})

    # --- cleanup: 8 ---
    def clean(current, entries):
        add("cleanup", {"current": current, "entries": entries})

    v0, v1, v2, v3 = rng.randint(0, 3), rng.randint(0, 3), rng.randint(4, 8), rng.randint(4, 8)
    clean(f"1.{rng.randint(0, 3)}.{rng.randint(0, 3)}", [
        {"name": f"Astryx_Setup_1.{v0}.0.exe", "kind": "file"},
        {"name": f"Astryx_Setup_1.{v1}.1.exe", "kind": "file"},
        {"name": f"Astryx_Setup_1.{v2}.2.exe", "kind": "file"},
        {"name": f"Astryx_Setup_1.{v3}.3.exe.part", "kind": "file"},
        {"name": "install.log", "kind": "file"},
        {"name": "notes.txt", "kind": "file"},
    ])
    clean("1.0.1", [
        {"name": "Astryx_Setup_1.0.0.exe", "kind": "dir"},
        {"name": "Astryx_Setup_1.0.1.exe.part", "kind": "dir"},
        {"name": "Astryx_Setup_1.0.0.exe.part", "kind": "file"},
        {"name": "sub", "kind": "dir"},
    ])
    clean("1.0.2", [
        {"name": "ASTRYX_SETUP_1.0.1.EXE", "kind": "file"},
        {"name": "astryx_setup_1.0.2.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.3.exe", "kind": "file"},
        {"name": "Foo.PART", "kind": "file"},
        {"name": "Astryx_Setup_V1.0.3.exe", "kind": "file"},
        {"name": "install.log", "kind": "file"},
    ])
    clean("1.2", [
        {"name": "Astryx_Setup_1.0.0.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.1.exe.part", "kind": "file"},
        {"name": "bar.part", "kind": "file"},
        {"name": "install.log", "kind": "file"},
    ])
    clean("", [
        {"name": "Astryx_Setup_1.0.0.exe", "kind": "file"},
        {"name": ".part", "kind": "file"},
    ])
    clean("v1.0.1", [
        {"name": "Astryx_Setup_01.00.01.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.01.exe", "kind": "file"},
        {"name": "Astryx_Setup_1.0.2.exe", "kind": "file"},
        {"name": "x.part", "kind": "file"},
    ])
    clean("1.0.1", [
        {"name": "Astryx_Setup_bad.exe", "kind": "file"},
        {"name": "Astryx_Setup_.exe", "kind": "file"},
        {"name": "foo.exe", "kind": "file"},
        {"name": "bar.part", "kind": "file"},
        {"name": ".part", "kind": "file"},
        {"name": "Astryx_Setup_1.0.0.exe.part", "kind": "file"},
        {"name": "install.log", "kind": "file"},
    ])
    cur = f"v{rng.randint(1, 2)}.{rng.randint(0, 2)}.{rng.randint(0, 2)}"
    pool = [
        f"Astryx_Setup_{rng.randint(0, 2)}.{rng.randint(0, 3)}.{rng.randint(0, 3)}.exe",
        f"astryx_setup_{rng.randint(0, 2)}.{rng.randint(0, 3)}.{rng.randint(0, 3)}.exe",
        f"Astryx_Setup_{rng.randint(0, 2)}.{rng.randint(0, 3)}.{rng.randint(0, 3)}.exe.part",
        "install.log", "blob.part", f"file{rng.randint(1, 9)}.txt",
    ]
    rng.shuffle(pool)
    chosen = []
    seen = set()
    for n in pool:
        if n not in seen:
            seen.add(n)
            chosen.append({"name": n, "kind": "file"})
    clean(cur, chosen[:rng.randint(4, len(chosen))])

    # --- fetch_latest: 12 ---
    def f_body(obj):
        return _json_body(obj).hex()

    rel1 = _fixed_release(tag="v" + _rand_ver(rng))
    add("fetch_latest", {"timeout": rng.choice([1, 5, 7, 15, 30]),
                         "response": _resp(chunks=[f_body(rel1)])})
    rel2 = _fixed_release(tag="v" + _rand_ver(rng))
    add("fetch_latest", {"timeout": rng.choice([5, 15, 30]),
                         "response": _resp(obj=rel2,
                                           final_url="https://api.github.com/repos/x/releases/latest")})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj={"message": "Not Found"}, status=404)})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj={"message": "boom"}, status=500)})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj=rel1,
                                           final_url="https://evil.example/releases/latest")})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(chunks=[b"{}".hex()], open_error="mất mạng")})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(chunks=[b"{}".hex()],
                                           open_error="connection refused")})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj=[1, 2, 3])})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj=rng.randint(0, 100))})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj="không phải object")})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(obj=None)})
    add("fetch_latest", {"timeout": 15,
                         "response": _resp(chunks=[{"repeat_hex": "78",
                                                    "count": MAX_RELEASE_BYTES + 1}])})

    # --- download: 16 ---
    def dl(url, sha, size, dest, response, progress=False, cancel_after=None,
           initial_cancel=False):
        add("download", {
            "url": url, "sha256": sha, "size": size, "dest": dest,
            "initial_cancel": initial_cancel, "cancel_after": cancel_after,
            "progress": progress, "response": response,
        })

    v = _rand_ver(rng)
    dest = f"Astryx_Setup_{v}.exe"
    data = _rand_data(rng)
    sha = _sha(data)
    dl(GOOD_URL, sha, len(data), dest,
       _resp_data(data, chunks=_split_chunks(rng, data)), progress=True)
    dl(GOOD_URL, sha, len(data), dest, _resp_data(data, chunks=[data.hex()]))
    dl(GOOD_URL, sha, len(data) + rng.randint(1, 5), dest,
       _resp_data(data, chunks=_split_chunks(rng, data)))
    over = _rand_data(rng, 6, 12)
    dl(GOOD_URL, _sha(over), len(over) - rng.randint(1, 4), dest,
       _resp_data(over, chunks=_split_chunks(rng, over)))
    dl(GOOD_URL, ("0" * 64) if sha != "0" * 64 else "1" * 64, len(data), dest,
       _resp_data(data, chunks=_split_chunks(rng, data)), progress=True)
    dl(GOOD_URL, sha, len(data) - rng.randint(1, 3), dest,
       _resp_data(data, chunks=_split_chunks(rng, data)))
    dl(rng.choice(["http://github.com/x.exe", "https://evil.example/x.exe"]),
       sha, len(data), dest, _resp_data(data))
    dl(GOOD_URL, rng.choice(["", "abc", "z" * 64, "a" * 63, "a" * 65]),
       len(data), dest, _resp_data(data), progress=True)
    dl(GOOD_URL, sha, rng.choice([0, -1, -99]), dest, _resp_data(data), progress=True)
    dl(GOOD_URL, sha, len(data), dest, _resp_data(data, status=404), progress=True)
    dl(GOOD_URL, sha, len(data), dest,
       _resp_data(data, final_url="https://evil.example/" + dest), progress=True)
    dl(GOOD_URL, sha, len(data), dest,
       _resp_data(data, open_error="mất mạng"), progress=True)
    dl(GOOD_URL, sha, len(data), dest, _resp_data(data), progress=True, initial_cancel=True)
    cnt = rng.choice([300000, 400000, 524288])
    rbyte = rng.choice(["78", "61", "62", "63"])
    big = bytes.fromhex(rbyte) * cnt
    bsha = _sha(big)
    bchunks = [{"repeat_hex": rbyte, "count": cnt // 2},
               {"repeat_hex": rbyte, "count": cnt - cnt // 2}]
    bdest = f"Astryx_Setup_{_rand_ver(rng)}.exe"
    dl(GOOD_URL, bsha, cnt, bdest, _resp_data(big, chunks=bchunks),
       cancel_after="initial")
    dl(GOOD_URL, bsha, cnt, bdest, _resp_data(big, chunks=bchunks),
       cancel_after="first_data")
    dl(GOOD_URL, bsha, cnt, bdest, _resp_data(big, chunks=bchunks),
       cancel_after=f"bytes:{cnt}")

    # --- install_command: 6 ---
    dver = _rand_ver(rng)
    cmds = [
        (rf"C:\Program Files\Astryx\Astryx_Setup_{dver}.exe",
         rf"C:\Program Files\Astryx\install.log"),
        (rf"C:\a b\Astryx_Setup_{dver}.exe", rf"C:\a b\install.log"),
        (rf'C:\a"b\Astryx_Setup_{dver}.exe', rf'C:\x y\install.log'),
        (rf"C:\x\Astryx_Setup_{dver}.exe", rf"C:\logs\a b\install.log"),
        (rf"\\server\share\Astryx_Setup_{dver}.exe",
         rf"\\server\share\update files\install.log"),
        ("", ""),
    ]
    for path, log in cmds:
        add("install_command", {"path": path, "log": log})

    # --- updater: 13 ---
    def mk_rel_for(data, tag, ver, *, digest=None, size=None, asset_name=None, url=None):
        if digest is None:
            digest = "sha256:" + _sha(data)
        if size is None:
            size = len(data)
        if asset_name is None:
            asset_name = f"Astryx_Setup_{ver}.exe"
        if url is None:
            url = f"https://github.com/thongkvq/Astryx/releases/download/{tag}/{asset_name}"
        return _release(tag=tag, version=ver, assets=[
            _asset(asset_name, size=size, url=url, digest=digest)])

    def base_ops_check(force=True):
        return [
            {"op": "check", "force": force},
            {"op": "wait_state", "states": ["available"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
        ]

    # 1) full flow version khac nhau + quit
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 8, 24)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(data, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "install"},
            {"op": "wait_quit", "count": 1, "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 2) skip blocks notify
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 6, 20)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel)],
        "ops": [{"op": "skip", "version": "v" + latest}] + base_ops_check() + [
            {"op": "info"}],
    })

    # 3) set_auto
    add("updater", {
        "current": _rand_ver(rng), "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [],
        "ops": [{"op": "info"},
                {"op": "set_auto", "on": rng.choice([False, True])},
                {"op": "info"},
                {"op": "set_auto", "on": rng.choice([False, True])},
                {"op": "info"}],
    })

    # 4) check error
    add("updater", {
        "current": _rand_ver(rng), "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(obj={"message": "boom"}, status=rng.choice([404, 500]))],
        "ops": [{"op": "check", "force": True},
                {"op": "wait_state", "states": ["error"], "timeout": 3.0},
                {"op": "wait_idle", "timeout": 3.0},
                {"op": "info"}],
    })

    # 5) cancel no-op when not downloading
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 5, 16)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel)],
        "ops": base_ops_check() + [{"op": "cancel"}, {"op": "info"}],
    })

    # 6) check non-force 12h (bi bo qua, roi stale thi chay)
    latest, current = _newer_versions(rng)
    clock0 = float(rng.randint(50000, 90000))
    last0 = int(clock0) - rng.randint(1, 40000)
    clock1 = float(last0 + 43200)
    same_rel = _release(tag="v" + current, version=current,
                        assets=[_asset(f"Astryx_Setup_{current}.exe")])
    add("updater", {
        "current": current,
        "cfg": {"update": {"auto_check": True, "skip_version": "",
                           "last_check": last0, "notified_version": ""}},
        "quit_delay": 0.05, "clock": clock0,
        "http": [_resp(same_rel)],
        "ops": [
            {"op": "check", "force": False},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
            {"op": "set_clock", "value": clock1},
            {"op": "check", "force": False},
            {"op": "wait_state", "states": ["none"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 7) check busy (force twice while gated)
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 5, 16)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel, gate="chk")],
        "ops": [
            {"op": "check", "force": True},
            {"op": "check", "force": True},
            {"op": "release", "gate": "chk"},
            {"op": "wait_state", "states": ["available"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 8) download then cancel
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 6, 20)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(data, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "wait_requests", "count": 2, "timeout": 3.0},
            {"op": "cancel"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 9) download fail HTTP 500
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 6, 20)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp(obj={"message": "boom"}, status=500, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["error"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 10) install after ready (pre-notified, goi install 2 lan)
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 7, 22)
    rel = mk_rel_for(data, "v" + latest, latest)
    cfg = {"update": {"auto_check": False, "skip_version": "",
                      "last_check": 0, "notified_version": latest}}
    add("updater", {
        "current": current, "cfg": cfg, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(data, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "install"},
            {"op": "install"},
            {"op": "wait_quit", "count": 1, "timeout": 3.0},
            {"op": "telemetry"},
        ],
    })

    # 11) launcher error
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 6, 18)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(data, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "install"},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
        "launcher_error": rng.choice(["không tạo được tiến trình", "lỗi tạo tiến trình giả"]),
    })

    # 12) quit callback after install
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 8, 20)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.04, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(data, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["ready"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "install"},
            {"op": "wait_quit", "count": 1, "timeout": 3.0},
            {"op": "info"},
        ],
    })

    # 13) download hash mismatch
    latest, current = _newer_versions(rng)
    data = _rand_data(rng, 8, 18)
    other = bytes((b ^ 0x5A) for b in data)
    rel = mk_rel_for(data, "v" + latest, latest)
    add("updater", {
        "current": current, "cfg": {}, "quit_delay": 0.05, "clock": 1000.0,
        "http": [_resp(rel), _resp_data(other, gate="dl")],
        "ops": base_ops_check() + [
            {"op": "download"},
            {"op": "release", "gate": "dl"},
            {"op": "wait_state", "states": ["error"], "timeout": 3.0},
            {"op": "wait_idle", "timeout": 3.0},
            {"op": "info"},
        ],
    })

    return cases


def build(seed):
    lines = fixed_cases()
    lines += generated_cases(seed)
    return lines


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", required=True)
    ns = ap.parse_args()
    lines = build(ns.seed)
    with open(ns.out, "w", encoding="utf-8", newline="") as f:
        for obj in lines:
            f.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n")
    print("ghi %d dong -> %s" % (len(lines), ns.out))


if __name__ == "__main__":
    main()
