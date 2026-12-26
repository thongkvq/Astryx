"""Test `turzx.quota` (chuyển từ turzx-screen-src/tests/test_quota.py sang unittest).

Cập nhật cho đường dẫn mặc định mới: UNC trước, ổ X: sau, override trong cfg.
"""

from __future__ import annotations

import json
import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

from turzx import quota

FIXTURE = Path(ROOT) / "tests" / "fixtures" / "quota_state.json"


def write_state(path: Path, doc: dict) -> Path:
    path.write_text(json.dumps(doc, ensure_ascii=False), encoding="utf-8")
    return path


def state(pools=None, claude=None, saved_at="2026-12-13T12:19:59+00:00") -> dict:
    doc = {"saved_at": saved_at}
    if claude is not None:
        doc["claude"] = claude
    doc["quota"] = {"fetched_at": saved_at, "error": None, "data": {"pools": pools or []}}
    return doc


def claude_section(buckets=None, **data_extra) -> dict:
    data = {"logged_in": True, "buckets": buckets or [], "verdict": None}
    data.update(data_extra)
    return {"fetched_at": "2026-12-13T12:19:58+00:00", "error": None, "data": data}


def bucket(left=None, label="5h", reset="2026-12-13T14:20:00+00:00", verdict=None) -> dict:
    item = {"label": label, "reset": reset}
    if left is not None:
        item["left"] = left
    if verdict is not None:
        item["verdict"] = verdict
    return item


def meta_pool(pool_id: str, buckets: list[dict]) -> dict:
    return {"id": pool_id, "buckets": buckets}


def meta_bucket(window="5h", remaining=0.9, reset="2026-12-13T14:20:00+00:00", verdict="ổn") -> dict:
    return {"window": window, "remaining": remaining, "reset": reset, "verdict": verdict}


class QuotaTestBase(unittest.TestCase):
    def setUp(self):
        quota.clear_cache()
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        quota.clear_cache()


class TestDefaultPath(QuotaTestBase):
    def test_none_off_windows(self):
        with mock.patch.object(quota.os, "name", "posix"), mock.patch.dict(
            os.environ, {"COMPUTERNAME": "TEST-PC"}, clear=True
        ):
            self.assertIsNone(quota.default_state_path())

    def test_lowercases_computername_and_unc(self):
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(
            os.environ, {"COMPUTERNAME": "Test-PC", quota.STATE_ROOT_ENV: r"\\nas\share\quota-tray\state;Z:\quota-tray\state"}, clear=True
        ):
            path = quota.default_state_path()
            self.assertIsNotNone(path)
            self.assertTrue(path.startswith("\\\\nas\\share\\"), path)
            self.assertTrue(path.endswith(os.sep + "test-pc" + os.sep + "state.json"))
            self.assertNotIn("Test-PC", path)

    def test_no_env_means_no_path(self):
        # Khong dat ASTRYX_QUOTA_ROOT -> khong doan duong dan nao (khong ghi cung trong code)
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(
            os.environ, {"COMPUTERNAME": "Test-PC"}, clear=True
        ):
            self.assertIsNone(quota.default_state_path())
            self.assertEqual(quota.state_paths(), [])

    def test_none_without_computername(self):
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(os.environ, {}, clear=True):
            self.assertIsNone(quota.default_state_path())

    def test_state_paths_order_and_override(self):
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(
            os.environ, {"COMPUTERNAME": "Test-PC", quota.STATE_ROOT_ENV: r"\\nas\share\quota-tray\state;Z:\quota-tray\state" + ";;Z:\\quota-tray\\state"}, clear=True
        ):
            paths = quota.state_paths()
            self.assertEqual(len(paths), 2)          # bo o trong va thu muc trung
            self.assertTrue(paths[0].startswith("\\\\nas\\share\\"))
            self.assertIn("z:", paths[1].lower())
            self.assertEqual(quota.state_paths(r"D:\custom\state.json"), [r"D:\custom\state.json"])

    def test_load_without_path_does_not_raise(self):
        with mock.patch.object(quota, "state_paths", return_value=[]):
            self.assertIsNone(quota.load(None))

    def test_load_tries_fallback_path(self):
        good = write_state(self.dir / "state.json", state(pools=[meta_pool("gemini", [meta_bucket(remaining=0.9)])]))
        with mock.patch.object(quota, "state_paths", return_value=[str(self.dir / "missing.json"), str(good)]):
            block = quota.load(None)
        self.assertIsNotNone(block)
        self.assertEqual(block["pools"][0]["buckets"][0]["left"], 90.0)


class TestFixture(QuotaTestBase):
    def _fixture_block(self, now=datetime(2026, 12, 13, 12, 25, tzinfo=timezone.utc)):
        return quota.load(FIXTURE, now=now)

    def test_fixture_pools_in_fixed_order(self):
        block = self._fixture_block()
        self.assertIsNotNone(block)
        self.assertEqual(
            [p["id"] for p in block["pools"]],
            ["claude", "chatgpt", "chatgptbiz", "gemini", "opencode"],
        )
        self.assertEqual(
            [p["name"] for p in block["pools"]],
            ["Claude", "GPT Plus", "GPT Biz", "Gemini", "DeepSeek"],
        )
        self.assertFalse(block["stale"])

    def test_fixture_claude_buckets_pass_through(self):
        claude = self._fixture_block()["pools"][0]
        self.assertEqual(
            [(b["label"], b["left"], b["verdict"]) for b in claude["buckets"]],
            [("5h", 54.0, None), ("tuần", 64.0, None)],
        )
        self.assertEqual(claude["buckets"][0]["reset"], "2026-12-13T14:20:00+00:00")

    def test_fixture_chatgpt_pools_scale_fraction_to_percent(self):
        pools = {p["id"]: p for p in self._fixture_block()["pools"]}
        self.assertEqual(
            [(b["label"], b["left"]) for b in pools["chatgpt"]["buckets"]],
            [("5h", 84.0), ("tuần", 46.0)],
        )
        self.assertEqual(
            [(b["label"], b["left"]) for b in pools["chatgptbiz"]["buckets"]],
            [("5h", 16.0), ("tuần", 76.0)],
        )

    def test_fixture_meta_pools_scale_fraction_to_percent(self):
        pools = {p["id"]: p for p in self._fixture_block()["pools"]}
        gemini = pools["gemini"]
        self.assertEqual([(b["label"], b["left"]) for b in gemini["buckets"]], [("5h", 93.7), ("tuần", 98.2)])

    def test_fixture_maps_window_labels(self):
        pools = {p["id"]: p for p in self._fixture_block()["pools"]}
        opencode = pools["opencode"]
        self.assertEqual([b["label"] for b in opencode["buckets"]], ["5h", "tuần", "tháng"])
        self.assertEqual([b["left"] for b in opencode["buckets"]], [99.0, 99.0, 100.0])
        self.assertEqual(opencode["buckets"][1]["verdict"], "DƯ")

    def test_fixture_skips_ag_claude_gpt_and_deepseek(self):
        block = self._fixture_block()
        ids = {p["id"] for p in block["pools"]}
        self.assertEqual(ids, {"claude", "chatgpt", "chatgptbiz", "gemini", "opencode"})
        text = json.dumps(block, ensure_ascii=False)
        self.assertNotIn("ag-claude-gpt", text)
        self.assertNotIn('"deepseek"', text)

    def test_missing_pools_does_not_fail(self):
        path = write_state(
            self.dir / "partial.json",
            state(
                claude=claude_section([bucket(left=50.0)]),
                pools=[meta_pool("gemini", [meta_bucket(remaining=0.8)])],
            ),
        )
        block = quota.load(path)
        self.assertEqual([p["id"] for p in block["pools"]], ["claude", "gemini"])


class TestTransforms(QuotaTestBase):
    def test_meta_pool_unknown_id_is_skipped(self):
        path = write_state(
            self.dir / "state.json",
            state(pools=[meta_pool("ag-claude-gpt", [meta_bucket()]), meta_pool("gemini", [meta_bucket()])]),
        )
        block = quota.load(path)
        self.assertEqual([p["id"] for p in block["pools"]], ["gemini"])

    def test_missing_left_is_none(self):
        path = write_state(
            self.dir / "state.json",
            state(pools=[meta_pool("gemini", [{"window": "weekly", "reset": None}])]),
        )
        gemini = quota.load(path)["pools"][0]
        self.assertIsNone(gemini["buckets"][0]["left"])
        self.assertIsNone(gemini["buckets"][0]["reset"])

    def test_clamps_to_0_100(self):
        path = write_state(
            self.dir / "state.json",
            state(
                saved_at="2026-12-13T12:19:59+00:00",
                claude=claude_section([bucket(left=140.0), bucket(label="tuần", left=-5.0)]),
                pools=[
                    meta_pool("gemini", [meta_bucket(remaining=1.0), meta_bucket(remaining=-0.4)]),
                    meta_pool("opencode-go", [meta_bucket(window="rolling", remaining=0.005)]),
                ],
            ),
        )
        block = quota.load(path)
        claude, gemini, opencode = block["pools"]
        self.assertEqual([b["left"] for b in claude["buckets"]], [100.0, 0.0])
        self.assertEqual([b["left"] for b in gemini["buckets"]], [100.0, 0.0])
        self.assertEqual(opencode["buckets"][0]["left"], 0.5)

    def test_value_above_one_treated_as_percent(self):
        path = write_state(
            self.dir / "state.json",
            state(pools=[meta_pool("gemini", [meta_bucket(remaining=87.5)])]),
        )
        self.assertEqual(quota.load(path)["pools"][0]["buckets"][0]["left"], 87.5)

    def test_numeric_strings_and_unknown_label(self):
        item = meta_bucket(window="daily", remaining="0.42")
        path = write_state(self.dir / "state.json", state(pools=[meta_pool("gemini", [item])]))
        b = quota.load(path)["pools"][0]["buckets"][0]
        self.assertEqual(b["label"], "daily")
        self.assertEqual(b["left"], 42.0)

    def test_claude_logged_out_is_omitted(self):
        path = write_state(
            self.dir / "state.json",
            state(
                claude=claude_section([bucket(left=10.0)], logged_in=False),
                pools=[meta_pool("gemini", [meta_bucket()])],
            ),
        )
        self.assertEqual([p["id"] for p in quota.load(path)["pools"]], ["gemini"])

    def test_claude_error_without_buckets_is_omitted(self):
        section = {"fetched_at": None, "error": "401 hết hạn", "data": {"logged_in": True, "buckets": []}}
        path = write_state(self.dir / "state.json", state(claude=section))
        self.assertEqual(quota.load(path)["pools"], [])

    def test_claude_error_with_buckets_still_shown(self):
        section = {"fetched_at": None, "error": "timeout", "data": {"logged_in": True, "buckets": [bucket(left=20.0)]}}
        path = write_state(self.dir / "state.json", state(claude=section))
        self.assertEqual([p["id"] for p in quota.load(path)["pools"]], ["claude"])

    def test_claude_verdict_falls_back_to_section(self):
        path = write_state(
            self.dir / "state.json",
            state(claude=claude_section([bucket(left=8.0)], verdict="THẤP")),
        )
        b = quota.load(path)["pools"][0]["buckets"][0]
        self.assertEqual(b["verdict"], "THẤP")


class TestStaleAndMissing(QuotaTestBase):
    def test_stale_false_when_fresh(self):
        now = datetime(2026, 12, 13, 12, 34, 59, tzinfo=timezone.utc)
        self.assertFalse(quota.load(FIXTURE, now=now)["stale"])

    def test_stale_true_after_fifteen_minutes(self):
        now = datetime(2026, 12, 13, 12, 40, 0, tzinfo=timezone.utc)
        self.assertTrue(quota.load(FIXTURE, now=now)["stale"])

    def test_stale_true_when_saved_at_missing(self):
        doc = state()
        del doc["saved_at"]
        path = write_state(self.dir / "state.json", doc)
        self.assertTrue(quota.load(path)["stale"])

    def test_stale_true_when_saved_at_invalid(self):
        path = write_state(self.dir / "state.json", state(saved_at="hôm qua"))
        self.assertTrue(quota.load(path)["stale"])

    def test_missing_file_returns_none(self):
        self.assertIsNone(quota.load(self.dir / "không-có.json"))

    def test_invalid_json_returns_none(self):
        path = self.dir / "state.json"
        path.write_text("{hỏng", encoding="utf-8")
        self.assertIsNone(quota.load(path))

    def test_json_without_pools_returns_empty_block(self):
        path = write_state(self.dir / "state.json", {"saved_at": "2026-12-13T12:19:59+00:00"})
        now = datetime(2026, 12, 13, 12, 25, tzinfo=timezone.utc)
        block = quota.load(path, now=now)
        self.assertEqual(block, {"stale": False, "pools": []})

    def test_cached_read_ignores_new_file_within_ttl(self):
        path = write_state(
            self.dir / "state.json",
            state(pools=[meta_pool("gemini", [meta_bucket(remaining=0.9)])]),
        )
        first = quota.load(path)
        self.assertEqual(first["pools"][0]["buckets"][0]["left"], 90.0)
        write_state(path, state(pools=[meta_pool("opencode-go", [meta_bucket(window="rolling", remaining=0.5)])]))
        cached = quota.load(path)
        self.assertEqual([p["id"] for p in cached["pools"]], ["gemini"])
        self.assertEqual(cached["pools"][0]["buckets"][0]["left"], 90.0)
        quota.clear_cache()
        fresh = quota.load(path)
        self.assertEqual([p["id"] for p in fresh["pools"]], ["opencode"])

    def test_cache_expires_after_ttl(self):
        path = write_state(
            self.dir / "state.json",
            state(pools=[meta_pool("gemini", [meta_bucket(remaining=0.9)])]),
        )
        quota.load(path)
        write_state(path, state(pools=[meta_pool("gemini", [meta_bucket(remaining=0.4)])]))
        later = os.stat(path).st_mtime + 5
        os.utime(path, (later, later))
        with mock.patch.object(quota, "CACHE_TTL_SECONDS", 0.0):
            self.assertEqual(quota.load(path)["pools"][0]["buckets"][0]["left"], 40.0)

    def test_stale_recomputed_per_call_while_doc_cached(self):
        path = write_state(self.dir / "state.json", state(saved_at="2026-12-13T12:00:00+00:00"))
        fresh = datetime(2026, 12, 13, 12, 10, tzinfo=timezone.utc)
        old = datetime(2026, 12, 13, 12, 30, tzinfo=timezone.utc)
        self.assertFalse(quota.load(path, now=fresh)["stale"])
        self.assertTrue(quota.load(path, now=old)["stale"])

    def test_default_stale_reference_is_now(self):
        saved_at = (datetime.now(timezone.utc) - timedelta(minutes=1)).isoformat()
        path = write_state(self.dir / "state.json", state(saved_at=saved_at))
        self.assertFalse(quota.load(path)["stale"])


if __name__ == "__main__":
    unittest.main()
