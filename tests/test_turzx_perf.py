"""Test cache hieu nang luong ve man TURZX: khuon hinh khong doi tung byte."""

from __future__ import annotations

import copy
import os
import sys
import tempfile
import unittest
from unittest import mock

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import turzx_screen as TS
from test_turzx_screen import SAMPLE_DATA, SAMPLE_HISTORY


class TestRenderCache(unittest.TestCase):
    def _clear(self) -> None:
        TS.clear_rect_cache()
        TS.clear_gauge_cache()
        with TS._BG_FIT_LOCK:
            TS._BG_FIT_CACHE.clear()
        with TS._IMAGE_CACHE_LOCK:
            TS._IMAGE_CACHE.clear()

    def test_all_default_layouts_identical_after_cache_cycle(self) -> None:
        frame = Image.new("RGBA", (320, 180), (30, 80, 140, 255))
        hist = {k: list(v) for k, v in SAMPLE_HISTORY.items()}
        alt = {
            k: (v * 0.7 + 1.0 if isinstance(v, (int, float)) and not isinstance(v, bool) else v)
            for k, v in SAMPLE_DATA.items()
        }
        with mock.patch.object(TS, "video_first_frame", lambda path: frame):
            for lid, layout in TS.default_layouts().items():
                size = TS.CANVAS_SIZES.get(layout.get("orient"), TS.CANVAS_SIZES["landscape"])
                t = 1766000000.0
                self._clear()
                cold = TS.render(layout, SAMPLE_DATA, hist, size, overlay=False, t=t).tobytes()
                hot = TS.render(layout, SAMPLE_DATA, hist, size, overlay=False, t=t).tobytes()
                self.assertEqual(cold, hot, lid)
                TS.render(layout, alt, hist, size, overlay=False, t=t)
                back = TS.render(layout, SAMPLE_DATA, hist, size, overlay=False, t=t).tobytes()
                self.assertEqual(cold, back, lid)


class TestVideoBackgroundCache(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.path = os.path.join(self._tmp.name, "bg.h264")
        with open(self.path, "wb") as fh:
            fh.write(b"0123456789")
        self._frame = Image.new("RGBA", (64, 36), (10, 20, 30, 255))
        with TS._BG_FIT_LOCK:
            TS._BG_FIT_CACHE.clear()

    def _layout(self, fit: str = "cover") -> dict:
        return {
            "name": "video",
            "orient": "landscape",
            "background": {"type": "video", "value": self.path, "fit": fit},
            "widgets": [],
        }

    def test_video_fit_cached_and_invalidated(self) -> None:
        calls = []
        orig_fit = TS._fit_rgba

        def counted(im, size, fit="cover"):
            calls.append((size, fit))
            return orig_fit(im, size, fit)

        with mock.patch.object(TS, "video_first_frame", side_effect=lambda p: self._frame), \
                mock.patch.object(TS, "_fit_rgba", side_effect=counted):
            layout = self._layout()
            im1 = TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 1)
            im2 = TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 1)
            self.assertEqual(im1.tobytes(), im2.tobytes())
            # Sua anh tra ve khong duoc lam ban cache.
            im2.putpixel((0, 0), (255, 0, 0, 255))
            im3 = TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(im1.tobytes(), im3.tobytes())
            # Doi fit -> tinh lai.
            layout["background"]["fit"] = "stretch"
            TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 2)
            # Doi mtime -> tinh lai.
            layout["background"]["fit"] = "cover"
            st = os.stat(self.path)
            os.utime(self.path, ns=(st.st_atime_ns, st.st_mtime_ns + 2_000_000_000))
            TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 3)
            # Doi size file -> tinh lai.
            with open(self.path, "ab") as fh:
                fh.write(b"x")
            TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 4)
            # Doi kich thuoc khung -> tinh lai.
            TS._make_background(layout, (320, 180), 0.0)
            self.assertEqual(len(calls), 5)

    def test_video_none_not_cached(self) -> None:
        calls = []
        with mock.patch.object(TS, "video_first_frame",
                               side_effect=lambda p: (calls.append(p), None)[1]), \
                mock.patch.object(TS, "_fit_rgba", side_effect=AssertionError("khong duoc goi")):
            layout = self._layout()
            TS._make_background(layout, (160, 90), 0.0)
            TS._make_background(layout, (160, 90), 0.0)
            self.assertEqual(len(calls), 2)
            with TS._BG_FIT_LOCK:
                self.assertEqual(len(TS._BG_FIT_CACHE), 0)


class TestSnapshotCfgCache(unittest.TestCase):
    def _ctrl(self):
        class Ctrl:
            pass

        ctrl = Ctrl()
        ctrl.turzx = {
            "enabled": True,
            "brightness": 50,
            "rotate": 0,
            "fps": 2,
            "active": "a",
            "layouts": TS.default_layouts(),
        }
        TS.fill_cfg({"turzx": ctrl.turzx})
        ctrl.cfg = {"turzx": ctrl.turzx}
        ctrl.applied = {"turzx": copy.deepcopy(ctrl.turzx)}
        return ctrl

    def test_snapshot_cfg_cache_applied_and_cfg_fallback(self) -> None:
        ctrl = self._ctrl()
        runner = TS.TurzxRunner(ctrl, log=lambda *a: None)
        with mock.patch.object(TS, "fill_cfg", wraps=TS.fill_cfg) as fill:
            r1 = runner._snapshot_cfg()
            r2 = runner._snapshot_cfg()
            r3 = runner._snapshot_cfg()
            self.assertEqual(fill.call_count, 1)
            self.assertEqual(r1["brightness"], 50)
            self.assertEqual(r2["brightness"], 50)
            self.assertEqual(r3["brightness"], 50)
            # Thay applied["turzx"] bang deepcopy moi -> nhan ngay.
            new = copy.deepcopy(ctrl.applied["turzx"])
            new["brightness"] = 77
            ctrl.applied["turzx"] = new
            r4 = runner._snapshot_cfg()
            self.assertEqual(fill.call_count, 2)
            self.assertEqual(r4["brightness"], 77)
            # Nhanh ctrl.cfg la ban nhap sua tai cho -> khong nho.
            ctrl.applied = {}
            ctrl.cfg["turzx"]["brightness"] = 30
            r5 = runner._snapshot_cfg()
            self.assertEqual(r5["brightness"], 30)
            self.assertEqual(fill.call_count, 3)
            ctrl.cfg["turzx"]["brightness"] = 40
            r6 = runner._snapshot_cfg()
            self.assertEqual(r6["brightness"], 40)
            self.assertEqual(fill.call_count, 4)


if __name__ == "__main__":
    unittest.main()
