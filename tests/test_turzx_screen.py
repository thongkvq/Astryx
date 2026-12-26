"""Test backend màn TURZX 5.2" (render widget, mẫu, nguồn, quota, nháp/áp dụng, runner)."""

from __future__ import annotations

import copy
import json
import os
import sys
import tempfile
import time
import unittest
from datetime import datetime, timezone
from unittest import mock

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import turzx_screen as TS
from turzx import quota

FIXTURE = os.path.join(ROOT, "tests", "fixtures", "quota_state.json")
LAYOUTS_REV3_FIXTURE = os.path.join(ROOT, "tests", "fixtures", "turzx_layouts_rev3.json")
SAMPLE_DATA = {
    "cpu_temp": 55.4,
    "cpu_load": 7.4,
    "cpu_power": 68.8,
    "cpu_clock": 4200,
    "cpu_clock_max": 5250,
    "gpu_temp": 30.4,
    "gpu_load": 0.0,
    "gpu_power": 28.8,
    "gpu_clock": 210,
    "gpu_mem_clock": 14001,
    "gpu_vram": 35.2,
    "gpu_fan": 0,
    "ram_temp": 36.0,
    "ram_temp_1": 36.0,
    "ram_temp_2": 35.5,
    "ram_load": 65.2,
    "ram_used_gb": 20.3,
    "ram_total_gb": 32.0,
    "fan_0": 1074,
    "fan_1": 1343,
    "fan_2": 1360,
    "fan_3": 942,
    "fan_4": 0,
    "fan_5": 0,
    "fan_6": 1500,
    "fan_0_pwm": 45,
    "fan_1_pwm": 40,
    "fan_2_pwm": 40,
    "fan_3_pwm": 35,
    "fan_4_pwm": 0,
    "fan_5_pwm": 0,
    "fan_6_pwm": 60,
    "pump_rpm": 3629,
    "pump_pwm": 60,
    "water_temp": 32.0,
    "water_flow": 45.0,
    "water_delta": 23.4,
    "leak_pressure": -1.7,
    "disk_temp": 40.0,
    "disk_0_temp": 40.0,
    "disk_1_temp": 37.0,
    "disk_2_temp": 38.0,
    "disk_3_temp": 54.0,
    "disk_read": 2.4,
    "disk_write": 0.8,
    "net_rx": 0.3,
    "net_tx": 0.1,
    "fps": 144,
    "quota_claude": 54.0,
    "quota_claude_5h": 54.0,
    "quota_claude_tuan": 64.0,
    "quota_chatgpt": 84.0,
    "quota_chatgpt_5h": 84.0,
    "quota_chatgpt_tuan": 46.0,
    "quota_chatgptbiz": 16.0,
    "quota_chatgptbiz_5h": 16.0,
    "quota_chatgptbiz_tuan": 76.0,
    "quota_gemini": 93.7,
    "quota_gemini_5h": 93.7,
    "quota_gemini_tuan": 98.2,
    "quota_opencode": 99.0,
    "quota_opencode_5h": 99.0,
    "quota_opencode_tuan": 99.0,
    "quota_opencode_thang": 100.0,
}
SAMPLE_HISTORY = {
    "cpu_temp": [50.0 + i * 0.1 for i in range(60)],
    "gpu_temp": [30.0 + i * 0.05 for i in range(60)],
    "fps": [144.0] * 60,
    "cpu_load": [5.0 + i * 0.2 for i in range(60)],
    "water_temp": [30.0 + i * 0.03 for i in range(60)],
    "net_rx": [10.0 + (i % 7) * 2.0 for i in range(60)],
    "net_tx": [3.0 + (i % 5) * 1.0 for i in range(60)],
    "disk_read": [50.0 + (i % 9) * 15.0 for i in range(60)],
    "disk_write": [20.0 + (i % 6) * 10.0 for i in range(60)],
}


def _layout_with(widget, orient="landscape"):
    size = TS.CANVAS_SIZES[orient]
    return {
        "name": "test",
        "orient": orient,
        "background": {"type": "color", "value": "#05070c", "fit": "cover"},
        "widgets": [widget],
    }


def _image_asset(tmpdir):
    # ảnh tĩnh + GIF 2 khung để test widget image và nền gif
    p_png = os.path.join(tmpdir, "a.png")
    Image.new("RGB", (40, 30), (220, 40, 40)).save(p_png)
    gif = Image.new("RGB", (40, 30), (20, 200, 40))
    frames = [Image.new("RGB", (40, 30), c) for c in ((20, 200, 40), (40, 40, 220))]
    p_gif = os.path.join(tmpdir, "a.gif")
    frames[0].save(p_gif, save_all=True, append_images=frames[1:], duration=100, loop=0)
    return p_png, p_gif


class TestWidgets(unittest.TestCase):
    def test_widget_types_cover_contract(self):
        types = {w["type"]: w for w in TS.widget_types()}
        for need in ("text", "value", "gauge", "bar", "graph", "clock", "image", "rect"):
            self.assertIn(need, types)
            self.assertIn("default_size", types[need])
            self.assertTrue(types[need]["props"])
        allowed_kinds = {"text", "number", "color", "select", "source", "bool", "file", "font"}
        for w in types.values():
            for p in w["props"]:
                self.assertIn(p["kind"], allowed_kinds, p)
                self.assertIn("key", p)
                self.assertIn("label", p)
                self.assertIn("default", p)
        # font/source kinds có mặt
        kinds = {p["kind"] for w in types.values() for p in w["props"]}
        self.assertTrue({"source", "font", "file", "color", "bool"} <= kinds)

    def test_fonts_and_fallback(self):
        self.assertGreaterEqual(len(TS.fonts()), 1)
        f = TS.get_font("BeVietnamPro-Regular", 20)
        self.assertIsNotNone(f)
        # tên font không tồn tại vẫn có fallback
        self.assertIsNotNone(TS.get_font("khong-ton-tai", 20))

    def test_render_each_widget_type_both_orientations_and_overlay(self):
        with tempfile.TemporaryDirectory() as tmp:
            p_png, p_gif = _image_asset(tmp)
            props = {
                "text": {"text": "Xin chào", "size": 30},
                "value": {"source": "cpu_temp", "label": "CPU", "decimals": 1, "warn": 50, "hot": 60},
                "gauge": {"source": "cpu_temp", "min": 0, "max": 100, "warn": 50, "hot": 60},
                "bar": {"source": "cpu_load", "label": "Tải", "decimals": 1},
                "graph": {"source": "cpu_temp", "seconds": 60, "color": "#00e5ff"},
                "clock": {"format": "%H:%M:%S", "size": 40},
                "image": {"path": p_png, "fit": "contain"},
                "rect": {"fill": "#102030", "alpha": 180, "radius": 12},
            }
            for wtype, p in props.items():
                for orient in ("landscape", "portrait"):
                    size = TS.CANVAS_SIZES[orient]
                    box_w, box_h = (300, 300) if wtype == "gauge" else (300, 180)
                    widget = {
                        "id": "w1", "type": wtype, "x": 30, "y": 30,
                        "w": box_w, "h": box_h, "z": 1, "props": p,
                    }
                    layout = _layout_with(widget, orient)
                    with self.subTest(widget=wtype, orient=orient, overlay=False):
                        img = TS.render(layout, SAMPLE_DATA, SAMPLE_HISTORY, size, overlay=False, t=1766000000.0)
                        self.assertEqual(img.size, size)
                        self.assertEqual(img.mode, "RGB")
                        # widget phải vẽ ra gì đó khác nền trơn
                        bg = Image.new("RGB", size, (5, 7, 12))
                        self.assertNotEqual(img.tobytes(), bg.tobytes(), f"{wtype} không vẽ gì")
                    with self.subTest(widget=wtype, orient=orient, overlay=True):
                        img = TS.render(layout, SAMPLE_DATA, SAMPLE_HISTORY, size, overlay=True, t=1766000000.0)
                        self.assertEqual(img.size, size)
                        self.assertEqual(img.mode, "RGBA")
                        # góc ngoài vùng widget phải trong suốt
                        self.assertEqual(img.getpixel((size[0] - 2, size[1] - 2))[3], 0)
                        # widget phải có pixel alpha > 0
                        self.assertGreater(img.getchannel("A").getextrema()[1], 0, f"{wtype} overlay trống")

    def test_bar_vertical_and_graph_empty(self):
        widget = {"id": "b", "type": "bar", "x": 10, "y": 10, "w": 80, "h": 240,
                  "props": {"source": "cpu_load", "direction": "vertical", "decimals": 0}}
        img = TS.render(_layout_with(widget, "portrait"), SAMPLE_DATA, {}, (720, 1280), t=0.0)
        self.assertEqual(img.size, (720, 1280))
        graph = {"id": "g", "type": "graph", "x": 10, "y": 10, "w": 300, "h": 180,
                 "props": {"source": "khong_co_du_lieu", "seconds": 60}}
        img2 = TS.render(_layout_with(graph, "landscape"), {}, {}, (1280, 720), t=0.0)
        self.assertEqual(img2.size, (1280, 720))

    def test_gif_background_animates_by_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            _png, p_gif = _image_asset(tmp)
            layout = {
                "name": "gif",
                "orient": "landscape",
                "background": {"type": "gif", "value": p_gif, "fit": "cover"},
                "widgets": [],
            }
            a = TS.render(layout, {}, {}, (1280, 720), t=0.0)
            b = TS.render(layout, {}, {}, (1280, 720), t=0.15)
            # GIF có 2 khung 100ms -> t=0 và t=0.15 (khung 1 & khung 2) khác màu
            self.assertNotEqual(a.getpixel((640, 360)), b.getpixel((640, 360)))

    def test_overlay_transparent_background(self):
        layout = _layout_with({"id": "t", "type": "text", "x": 40, "y": 40, "w": 300, "h": 100,
                               "props": {"text": "ABC", "size": 40, "color": "#ff0000"}})
        img = TS.render(layout, {}, {}, (1280, 720), overlay=True, t=0.0)
        self.assertEqual(img.mode, "RGBA")
        self.assertEqual(img.getpixel((0, 0)), (0, 0, 0, 0))
        self.assertGreater(img.getchannel("A").getextrema()[1], 0)

    def test_quota_inverted_thresholds(self):
        props = dict(TS._QUOTA_THRESH)
        green = TS.parse_color("#3fb950")
        yellow = TS.parse_color("#ffb826")
        red = TS.parse_color("#ff2a5c")
        self.assertEqual(TS._threshold_color(80.0, props, "#3fb950"), green)
        self.assertEqual(TS._threshold_color(50.1, props, "#3fb950"), green)
        self.assertEqual(TS._threshold_color(50.0, props, "#3fb950"), yellow)
        self.assertEqual(TS._threshold_color(35.0, props, "#3fb950"), yellow)
        self.assertEqual(TS._threshold_color(20.0, props, "#3fb950"), yellow)
        self.assertEqual(TS._threshold_color(19.9, props, "#3fb950"), red)
        self.assertEqual(TS._threshold_color(0.0, props, "#3fb950"), red)
        self.assertEqual(TS._threshold_color(None, props, "#3fb950"), green)

    def test_chamfer_rect_and_glow_graph_render(self):
        rect = {"id": "r", "type": "rect", "x": 20, "y": 20, "w": 300, "h": 140,
                "props": {"fill": "#130a0d", "alpha": 230, "chamfer": 18, "outline": "#ff0033", "border_width": 2}}
        img = TS.render(_layout_with(rect), {}, {}, (1280, 720), t=0.0)
        # goc bi vat nen pixel goc tren-trai (20, 20) van la mau nen
        self.assertEqual(img.getpixel((20, 20)), (5, 7, 12))
        self.assertNotEqual(img.getpixel((120, 80)), (5, 7, 12))
        graph = {"id": "g", "type": "graph", "x": 20, "y": 20, "w": 360, "h": 180,
                 "props": {"source": "cpu_temp", "color": "#00f5ff", "glow": 6, "seconds": 60}}
        img2 = TS.render(_layout_with(graph), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
        self.assertEqual(img2.size, (1280, 720))


class TestTemplates(unittest.TestCase):
    def test_at_least_twelve_templates(self):
        tpls = TS.templates()
        self.assertGreaterEqual(len(tpls), 12)
        ids = [t["id"] for t in tpls]
        self.assertEqual(len(ids), len(set(ids)))
        by_id = {t["id"]: t for t in tpls}
        self.assertEqual(by_id["goc"]["orient"], "landscape")
        self.assertEqual(by_id["goc"]["layout"]["background"]["type"], "video")
        self.assertEqual(by_id["goc"]["layout"]["background"]["value"], "bg_rog.h264")
        self.assertEqual(by_id["hud_game"]["layout"]["background"]["type"], "video")
        self.assertEqual(by_id["hud_game"]["layout"]["background"]["value"], "bg_rog.h264")
        self.assertEqual(by_id["doc"]["orient"], "portrait")
        self.assertEqual(by_id["doc"]["layout"]["orient"], "portrait")
        self.assertEqual(by_id["doc_tongquan2"]["orient"], "portrait")
        self.assertEqual(by_id["game"]["layout"]["orient"], "landscape")
        for t in tpls:
            self.assertEqual(t["layout"].get("template"), t["id"])
            self.assertEqual(t["layout"].get("rev"), TS.TEMPLATE_REV)

    def test_templates_widgets_within_canvas_and_no_unintended_overlap(self):
        for t in TS.templates():
            layout = t["layout"]
            cw, ch = TS.CANVAS_SIZES[layout["orient"]]
            widgets = layout["widgets"]
            with self.subTest(template=t["id"]):
                for w in widgets:
                    x, y, ww, hh = w["x"], w["y"], w["w"], w["h"]
                    self.assertGreaterEqual(x, 0, f"{t['id']}.{w['id']} x < 0")
                    self.assertGreaterEqual(y, 0, f"{t['id']}.{w['id']} y < 0")
                    self.assertLessEqual(x + ww, cw, f"{t['id']}.{w['id']} tràn phải ({x + ww} > {cw})")
                    self.assertLessEqual(y + hh, ch, f"{t['id']}.{w['id']} tràn dưới ({y + hh} > {ch})")
                non_rects = [w for w in widgets if w["type"] != "rect"]
                for i in range(len(non_rects)):
                    a = non_rects[i]
                    for j in range(i + 1, len(non_rects)):
                        b = non_rects[j]
                        if a["z"] != b["z"]:
                            continue
                        overlap_x = a["x"] < b["x"] + b["w"] and b["x"] < a["x"] + a["w"]
                        overlap_y = a["y"] < b["y"] + b["h"] and b["y"] < a["y"] + a["h"]
                        self.assertFalse(
                            overlap_x and overlap_y,
                            f"{t['id']}: {a['id']} ({a['x']},{a['y']},{a['w']},{a['h']}) chồng {b['id']} ({b['x']},{b['y']},{b['w']},{b['h']})",
                        )

    def test_templates_quota_has_5h_and_tuan(self):
        required_quota = {
            "quota_claude_5h",
            "quota_claude_tuan",
            "quota_chatgpt_5h",
            "quota_chatgpt_tuan",
            "quota_chatgptbiz_5h",
            "quota_chatgptbiz_tuan",
            "quota_gemini_5h",
            "quota_gemini_tuan",
            "quota_opencode_5h",
            "quota_opencode_tuan",
        }
        weekly_5 = {
            "quota_claude_tuan",
            "quota_chatgpt_tuan",
            "quota_chatgptbiz_tuan",
            "quota_gemini_tuan",
            "quota_opencode_tuan",
        }
        by_id = {t["id"]: t["layout"] for t in TS.templates()}
        full_ids = (
            "goc", "tongquan", "game", "doc",
            "rog", "rog_strix", "rog_strix_doc",
            "rog_glacial", "rog_glacial_doc",
            "rog_astral", "rog_astral_doc",
            "cyberpunk", "ai_quota", "doc_tongquan2",
        )
        for tid in full_ids:
            with self.subTest(template=tid):
                srcs = set(TS.layout_sources(by_id[tid]))
                self.assertTrue(required_quota <= srcs, f"{tid} thiếu quota: {required_quota - srcs}")
        for tid in ("toigian", "doc_toigian"):
            with self.subTest(template=tid):
                srcs = set(TS.layout_sources(by_id[tid]))
                self.assertTrue(weekly_5 <= srcs, f"{tid} thiếu quota tuần: {weekly_5 - srcs}")
        self.assertIn("quota_opencode_thang", TS.layout_sources(by_id["ai_quota"]))
        # khong con nhan OpenCode o bat ky mau nao
        for tid, lay in by_id.items():
            for w in lay["widgets"]:
                p = w.get("props") or {}
                for k in ("text", "label"):
                    val = str(p.get(k) or "")
                    self.assertNotIn("opencode", val.lower(), f"{tid}.{w['id']} còn chữ OpenCode: {val}")
        # các mẫu vẫn render an toàn khi thiếu toàn bộ hoặc một phần quota, hoặc 100%
        empty_quota_data = {k: (None if k.startswith("quota_") else v) for k, v in SAMPLE_DATA.items()}
        partial_quota_data = {k: (None if k.startswith("quota_chatgpt") else v) for k, v in SAMPLE_DATA.items()}
        full100_quota_data = {k: (100.0 if k.startswith("quota_") else v) for k, v in SAMPLE_DATA.items()}
        for tid in ("goc", "ai_quota", "toigian", "doc_toigian", "doc", "rog_astral", "rog_astral_doc"):
            lay = by_id[tid]
            size = TS.CANVAS_SIZES[lay["orient"]]
            for d in (empty_quota_data, partial_quota_data, full100_quota_data):
                img = TS.render(lay, d, SAMPLE_HISTORY, size, t=1766000000.0)
                self.assertEqual(img.size, size)

    def test_templates_quota_typography_no_clip_longest_values(self):
        # Moi widget quota co co chu >= 16px va khong bi cat/thu nho voi "100%" hay "--"
        def _measure_w(txt, font, ls=0):
            if ls > 0 and len(txt) > 1:
                total = 0
                for ch in txt:
                    bb = TS._text_bbox(font, ch)
                    total += (bb[2] - bb[0]) + ls
                return max(0, total - ls)
            bb = TS._text_bbox(font, txt)
            return bb[2] - bb[0]

        for t in TS.templates():
            tid = t["id"]
            lay = t["layout"]
            for w in lay["widgets"]:
                p = w.get("props") or {}
                src = str(p.get("source") or "")
                wid = str(w.get("id") or "")
                is_quota_w = src.startswith("quota_") or wid.startswith("q_") or tid == "ai_quota"
                if not is_quota_w:
                    continue
                if w["type"] == "text":
                    sz = int(p.get("size", 24))
                    self.assertGreaterEqual(sz, 16, f"{tid}.{wid} text size < 16 ({sz})")
                    txt = str(p.get("text") or "")
                    if txt:
                        font = TS.get_font(p.get("font", "BeVietnamPro-Regular"), sz)
                        tw = _measure_w(txt, font, int(p.get("letter_spacing", 0)))
                        self.assertLessEqual(tw, w["w"] + 2, f"{tid}.{wid} text '{txt}' tràn rộng ({tw} > {w['w']})")
                elif w["type"] == "value":
                    sz = int(p.get("size", 24))
                    self.assertGreaterEqual(sz, 16, f"{tid}.{wid} value size < 16 ({sz})")
                    font_name = p.get("font", "JetBrainsMono-Bold")
                    for sample_txt in ("100%", "--"):
                        font = TS.get_font(font_name, sz)
                        tw = _measure_w(sample_txt, font, 0)
                        self.assertLessEqual(tw, w["w"] + 2, f"{tid}.{wid} value '{sample_txt}' tràn rộng ({tw} > {w['w']})")
                    if p.get("show_label") and p.get("label"):
                        lsz = int(p.get("label_size", 16))
                        self.assertGreaterEqual(lsz, 16, f"{tid}.{wid} label_size < 16 ({lsz})")
                elif w["type"] == "bar":
                    if p.get("show_label") or p.get("show_value"):
                        lsz = int(p.get("label_size", 16))
                        self.assertGreaterEqual(lsz, 16, f"{tid}.{wid} bar label_size < 16 ({lsz})")
                        vsz = int(p.get("value_size", lsz))
                        self.assertGreaterEqual(vsz, 16, f"{tid}.{wid} bar value_size < 16 ({vsz})")

    def test_templates_render_right_sizes_and_use_real_sources(self):
        tpls = TS.templates()
        for t in tpls:
            layout = t["layout"]
            size = TS.CANVAS_SIZES[layout["orient"]]
            with self.subTest(template=t["id"]):
                img = TS.render(layout, SAMPLE_DATA, SAMPLE_HISTORY, size, overlay=False, t=1766000000.0)
                self.assertEqual(img.size, size)
                self.assertEqual(img.mode, "RGB")
                # mẫu gốc phải render được cả lớp phủ RGBA
                if t["id"] == "goc":
                    ov = TS.render(layout, SAMPLE_DATA, SAMPLE_HISTORY, size, overlay=True, t=1766000000.0)
                    self.assertEqual(ov.mode, "RGBA")
                    self.assertEqual(ov.size, size)
                srcs = TS.layout_sources(layout)
                self.assertTrue(srcs, "mẫu phải dùng nguồn dữ liệu")
                # đúng nguồn trên máy: CPU/GPU/RAM/quạt/nước/SSD/quota
                if t["id"] in ("tongquan", "goc"):
                    self.assertIn("cpu_temp", srcs)
                    self.assertIn("gpu_temp", srcs)
                    self.assertIn("ram_temp", srcs)
                    self.assertIn("pump_rpm", srcs)
                    self.assertIn("water_temp", srcs)
                    self.assertIn("disk_0_temp", srcs)
                if t["id"] == "tongquan":
                    self.assertEqual(len([s for s in srcs if s.startswith("fan_")]), 7)
                    self.assertIn("ram_used_gb", srcs)
                if t["id"] == "goc":
                    self.assertIn("ram_temp_1", srcs)
                    self.assertIn("ram_temp_2", srcs)
                if t["id"] in ("goc", "tongquan", "game", "doc"):
                    self.assertTrue(any(s.startswith("quota_") for s in srcs))
        # nguồn đúng phần cứng máy chủ
        all_srcs = [s for t in tpls for s in TS.layout_sources(t["layout"])]
        for need in ("ram_temp_1", "ram_temp_2", "gpu_temp", "cpu_temp", "fps", "disk_0_temp"):
            self.assertIn(need, all_srcs)

    def test_save_render_samples_to_delegate(self):
        out_dir = os.path.join(ROOT, ".delegate")
        paths = TS.save_render_samples(out_dir)
        self.assertGreaterEqual(len(paths), len(TS.templates()) + 1)
        for p in paths:
            self.assertTrue(os.path.isfile(p), p)
            self.assertIn("turzx-render-", os.path.basename(p))
            with Image.open(p) as im:
                self.assertGreaterEqual(min(im.size), 720)
        # ảnh mẫu dọc phải 720x1280
        with Image.open(os.path.join(out_dir, "turzx-render-doc.png")) as im:
            self.assertEqual(im.size, (720, 1280))
        with Image.open(os.path.join(out_dir, "turzx-render-goc.png")) as im:
            self.assertEqual(im.size, (1280, 720))


class TestConfig(unittest.TestCase):
    def test_fill_cfg_defaults_and_clamping(self):
        cfg = {}
        t = TS.fill_cfg(cfg)
        self.assertTrue(t["enabled"])
        self.assertEqual(t["brightness"], 80)
        self.assertEqual(t["rotate"], 0)
        self.assertEqual(t["fps"], 2)
        self.assertEqual(t["quota_state"], "")
        self.assertGreaterEqual(len(t["layouts"]), 4)
        self.assertIn(t["active"], t["layouts"])
        self.assertEqual(t["layouts"][t["active"]]["orient"], "landscape")

        cfg2 = {"turzx": {"enabled": False, "brightness": 999, "rotate": 45, "fps": 99,
                          "active": "khong_co", "layouts": {"a": {"name": "A", "orient": "bogus",
                          "background": {"type": "bogus"}, "widgets": [
                              {"id": "w", "type": "value", "x": "1", "y": 2, "w": 0, "h": -5,
                               "props": {"source": "cpu_temp", "bogus_prop": 1}},
                              {"id": "bad", "type": "khong_co"},
                          ]}}}}
        t2 = TS.fill_cfg(cfg2)
        self.assertFalse(t2["enabled"])
        self.assertEqual(t2["brightness"], 100)
        self.assertEqual(t2["rotate"], 0)
        self.assertEqual(t2["fps"], 10)
        self.assertEqual(t2["active"], "a")
        lay = t2["layouts"]["a"]
        self.assertEqual(lay["orient"], "landscape")
        self.assertEqual(lay["background"]["type"], "color")
        self.assertEqual(len(lay["widgets"]), 1)
        self.assertEqual(lay["widgets"][0]["w"], 1)
        self.assertEqual(lay["widgets"][0]["h"], 1)
        self.assertEqual(lay["widgets"][0]["props"]["source"], "cpu_temp")
        self.assertEqual(lay["widgets"][0]["props"]["bogus_prop"], 1)

    def test_fill_cfg_upgrade_rev_and_edited(self):
        old_goc = {
            "name": "Turzx Screen cũ",
            "orient": "landscape",
            "background": {"type": "color", "value": "#000000"},
            "widgets": [{"id": "old", "type": "text", "x": 0, "y": 0, "w": 100, "h": 40, "props": {"text": "OLD"}}],
        }
        old_custom_from_tpl = {
            "name": "Game v1",
            "orient": "landscape",
            "template": "game",
            "rev": 1,
            "background": {"type": "color", "value": "#000000"},
            "widgets": [],
        }
        edited_from_tpl = {
            "name": "Đã tự sửa",
            "orient": "landscape",
            "template": "tongquan",
            "rev": 1,
            "edited": True,
            "background": {"type": "color", "value": "#111111"},
            "widgets": [{"id": "mine", "type": "text", "x": 10, "y": 10, "w": 120, "h": 40, "props": {"text": "MINE"}}],
        }
        edited_legacy = {
            "name": "Doc đã sửa",
            "orient": "portrait",
            "edited": True,
            "background": {"type": "color", "value": "#222222"},
            "widgets": [{"id": "keep", "type": "text", "x": 10, "y": 10, "w": 120, "h": 40, "props": {"text": "KEEP"}}],
        }
        user_blank = {
            "name": "Tự tạo",
            "orient": "landscape",
            "background": {"type": "color", "value": "#333333"},
            "widgets": [],
        }
        cfg = {
            "turzx": {
                "active": "goc",
                "layouts": {
                    "goc": old_goc,
                    "my_game": old_custom_from_tpl,
                    "tongquan": edited_from_tpl,
                    "doc": edited_legacy,
                    "custom_1": user_blank,
                },
            }
        }
        t = TS.fill_cfg(cfg)
        # 1) Legacy id khong co rev -> nang cap len mau moi
        self.assertEqual(t["layouts"]["goc"]["rev"], TS.TEMPLATE_REV)
        self.assertEqual(t["layouts"]["goc"]["template"], "goc")
        self.assertIn("quota_claude_tuan", TS.layout_sources(t["layouts"]["goc"]))
        # 2) Layout co template + rev cu + chua edited -> nang cap
        self.assertEqual(t["layouts"]["my_game"]["rev"], TS.TEMPLATE_REV)
        self.assertEqual(t["layouts"]["my_game"]["template"], "game")
        self.assertIn("quota_claude_tuan", TS.layout_sources(t["layouts"]["my_game"]))
        # 3) Layout co edited=True -> giu nguyen, khong bi de
        self.assertEqual(t["layouts"]["tongquan"]["name"], "Đã tự sửa")
        self.assertTrue(t["layouts"]["tongquan"]["edited"])
        self.assertEqual(t["layouts"]["tongquan"]["widgets"][0]["id"], "mine")
        # 4) Legacy id nhung co edited=True -> giu nguyen
        self.assertEqual(t["layouts"]["doc"]["name"], "Doc đã sửa")
        self.assertTrue(t["layouts"]["doc"]["edited"])
        self.assertEqual(t["layouts"]["doc"]["widgets"][0]["id"], "keep")
        # 5) Layout tu tao khong trung template -> giu nguyen
        self.assertEqual(t["layouts"]["custom_1"]["name"], "Tự tạo")
        self.assertNotIn("template", t["layouts"]["custom_1"])

    def test_fill_cfg_rev4_upgrade_scenarios(self):
        rev3_groups = TS._rev3_quota_upgrades()
        self.assertEqual(len(rev3_groups), 16)
        other_w = {
            "id": "custom_title",
            "type": "text",
            "x": 16,
            "y": 16,
            "w": 220,
            "h": 40,
            "z": 3,
            "props": {"text": "MY TITLE", "size": 24, "color": "#abcdef"},
        }

        # 1) Unedited rev 3 -> thay bang mau moi nhung giu ten chu may dat va khoa layout
        unedited = {
            "name": "Màn ROG của tôi",
            "orient": "landscape",
            "template": "rog_strix",
            "rev": 3,
            "background": {"type": "color", "value": "#000000"},
            "widgets": [],
        }

        # 2) Edited rev 3, nhom quota con nguyen ban -> thay dung nhom quota trong khung cu
        astral_rev3_q = copy.deepcopy(rev3_groups["rog_astral"]["old"])
        rx0 = min(w["x"] for w in astral_rev3_q)
        ry0 = min(w["y"] for w in astral_rev3_q)
        rx1 = max(w["x"] + w["w"] for w in astral_rev3_q)
        ry1 = max(w["y"] + w["h"] for w in astral_rev3_q)
        astral_rect = (rx0, ry0, rx1 - rx0, ry1 - ry0)
        edited_intact = {
            "name": "ROG Astral riêng",
            "orient": "landscape",
            "template": "rog_astral",
            "rev": 3,
            "edited": True,
            "background": {"type": "image", "value": "custom_bg.png", "fit": "cover"},
            "widgets": [copy.deepcopy(other_w)] + astral_rev3_q,
        }

        # 3) Edited rev 3, nhom quota da bi sua 1 truong -> giu nguyen ca nhom
        goc_rev3_mod = copy.deepcopy(rev3_groups["goc"]["old"])
        goc_rev3_mod[0]["x"] += 10
        edited_mod_quota = {
            "name": "Gốc đã sửa quota",
            "orient": "landscape",
            "template": "goc",
            "rev": 3,
            "edited": True,
            "background": {"type": "color", "value": "#111111"},
            "widgets": [copy.deepcopy(other_w)] + goc_rev3_mod,
        }

        # 4) Edited rev 3, xoa bot 1 widget quota -> giu nguyen ca nhom
        goc_rev3_del = copy.deepcopy(rev3_groups["goc"]["old"][:-1])
        edited_del_quota = {
            "name": "Gốc đã xoá quota",
            "orient": "landscape",
            "template": "goc",
            "rev": 3,
            "edited": True,
            "background": {"type": "color", "value": "#222222"},
            "widgets": [copy.deepcopy(other_w)] + goc_rev3_del,
        }

        cfg = {
            "turzx": {
                "active": "my_key_strix",
                "layouts": {
                    "my_key_strix": unedited,
                    "my_astral": edited_intact,
                    "my_goc_mod": edited_mod_quota,
                    "my_goc_del": edited_del_quota,
                },
            }
        }
        t = TS.fill_cfg(cfg)

        # Kiem tra 1: unedited
        l1 = t["layouts"]["my_key_strix"]
        self.assertEqual(l1["name"], "Màn ROG của tôi")
        self.assertEqual(l1["template"], "rog_strix")
        self.assertEqual(l1["rev"], TS.TEMPLATE_REV)
        self.assertFalse(l1.get("edited"))
        self.assertIn("quota_chatgpt_5h", TS.layout_sources(l1))
        self.assertIn("quota_chatgptbiz_tuan", TS.layout_sources(l1))

        # Kiem tra 2: edited intact -> giu widget ngoai + nen + ten + edited=True, thay nhom quota trong dung khung cu
        l2 = t["layouts"]["my_astral"]
        self.assertEqual(l2["name"], "ROG Astral riêng")
        self.assertEqual(l2["rev"], TS.TEMPLATE_REV)
        self.assertTrue(l2.get("edited"))
        self.assertEqual(l2["background"]["value"], "custom_bg.png")
        kept = [w for w in l2["widgets"] if w["id"] == "custom_title"]
        self.assertEqual(len(kept), 1)
        self.assertEqual(kept[0]["props"]["text"], "MY TITLE")
        self.assertEqual(kept[0]["props"]["color"], "#abcdef")
        q_widgets = [w for w in l2["widgets"] if w["id"] != "custom_title"]
        rx, ry, rw, rh = astral_rect
        for qw in q_widgets:
            self.assertGreaterEqual(qw["x"], rx)
            self.assertGreaterEqual(qw["y"], ry)
            self.assertLessEqual(qw["x"] + qw["w"], rx + rw)
            self.assertLessEqual(qw["y"] + qw["h"], ry + rh)
        srcs2 = set(TS.layout_sources(l2))
        for need in (
            "quota_claude_5h", "quota_claude_tuan",
            "quota_chatgpt_5h", "quota_chatgpt_tuan",
            "quota_chatgptbiz_5h", "quota_chatgptbiz_tuan",
            "quota_gemini_5h", "quota_gemini_tuan",
            "quota_opencode_5h", "quota_opencode_tuan",
        ):
            self.assertIn(need, srcs2)

        # Kiem tra 3 & 4: edited mod / del -> de nguyen nhom quota, dat rev=4, edited=True
        l3 = t["layouts"]["my_goc_mod"]
        self.assertEqual(l3["rev"], TS.TEMPLATE_REV)
        self.assertTrue(l3.get("edited"))
        self.assertNotIn("quota_chatgpt_5h", TS.layout_sources(l3))
        self.assertEqual(len(l3["widgets"]), 1 + len(goc_rev3_mod))

        l4 = t["layouts"]["my_goc_del"]
        self.assertEqual(l4["rev"], TS.TEMPLATE_REV)
        self.assertTrue(l4.get("edited"))
        self.assertNotIn("quota_chatgpt_5h", TS.layout_sources(l4))
        self.assertEqual(len(l4["widgets"]), 1 + len(goc_rev3_del))

        # Chay lan hai khong duoc doi gi them (idempotent)
        snap = copy.deepcopy(cfg)
        TS.fill_cfg(cfg)
        self.assertEqual(cfg, snap)

        # 5) Layout cu co edited:true nhung KHONG co truong template, khoa trung ten mau (goc, doc)
        goc_intact_ws = [copy.deepcopy(other_w)] + copy.deepcopy(rev3_groups["goc"]["old"])
        doc_mod_q = copy.deepcopy(rev3_groups["doc"]["old"])
        doc_mod_q[1]["x"] += 6
        doc_mod_ws = [copy.deepcopy(other_w)] + doc_mod_q
        cfg_legacy = {
            "turzx": {
                "active": "goc",
                "layouts": {
                    "goc": {
                        "name": "Gốc cũ không template",
                        "orient": "landscape",
                        "edited": True,
                        "background": {"type": "video", "value": "bg_rog.h264", "fit": "cover"},
                        "widgets": goc_intact_ws,
                    },
                    "doc": {
                        "name": "Dọc cũ sửa quota",
                        "orient": "portrait",
                        "edited": True,
                        "background": {"type": "color", "value": "#05070c", "fit": "cover"},
                        "widgets": doc_mod_ws,
                    },
                },
            }
        }
        tl = TS.fill_cfg(cfg_legacy)
        # Nhom quota con y nguyen rev 3 -> thay bang 5 nguon va dat rev=4
        lg_ok = tl["layouts"]["goc"]
        self.assertEqual(lg_ok["rev"], TS.TEMPLATE_REV)
        self.assertTrue(lg_ok.get("edited"))
        self.assertEqual(lg_ok["widgets"][0]["id"], "custom_title")
        g_srcs = set(TS.layout_sources(lg_ok))
        for need in (
            "quota_claude_5h", "quota_claude_tuan",
            "quota_chatgpt_5h", "quota_chatgpt_tuan",
            "quota_chatgptbiz_5h", "quota_chatgptbiz_tuan",
            "quota_gemini_5h", "quota_gemini_tuan",
            "quota_opencode_5h", "quota_opencode_tuan",
        ):
            self.assertIn(need, g_srcs)
        # Nhom quota da bi sua -> de yen nhom quota va dat rev=4
        ld_keep = tl["layouts"]["doc"]
        self.assertEqual(ld_keep["rev"], TS.TEMPLATE_REV)
        self.assertTrue(ld_keep.get("edited"))
        self.assertNotIn("quota_chatgpt_5h", TS.layout_sources(ld_keep))
        self.assertEqual(len(ld_keep["widgets"]), len(doc_mod_ws))
        self.assertEqual(ld_keep["widgets"][2]["x"], doc_mod_q[1]["x"])
        # Chay lan 2 khong doi gi them
        snap_legacy = copy.deepcopy(cfg_legacy)
        TS.fill_cfg(cfg_legacy)
        self.assertEqual(cfg_legacy, snap_legacy)

    def test_fill_cfg_real_rev3_layouts_fixture(self):
        with open(LAYOUTS_REV3_FIXTURE, encoding="utf-8") as fh:
            cfg = json.load(fh)
        layouts = cfg["turzx"]["layouts"]
        self.assertEqual(len(layouts), 5)
        self.assertEqual(
            {lid for lid, lay in layouts.items() if lay.get("edited")},
            {"layout_f8e11dca", "layout_b65a9cb4"},
        )
        self.assertEqual(
            {lay.get("template") for lid, lay in layouts.items() if not lay.get("edited")},
            {"tongquan", "game", "rog_strix"},
        )
        before = {lid: TS.normalize_layout(lid, lay) for lid, lay in layouts.items()}
        t = TS.fill_cfg(cfg)
        up = TS._rev3_quota_upgrades()
        pools_order = ["quota_claude", "quota_chatgpt", "quota_chatgptbiz", "quota_gemini", "quota_opencode"]
        for lid, orig in before.items():
            with self.subTest(layout=lid):
                lay = t["layouts"][lid]
                self.assertEqual(lay["name"], orig["name"])
                self.assertEqual(lay["rev"], TS.TEMPLATE_REV)
                self.assertEqual(bool(lay.get("edited")), bool(orig.get("edited")))
                spec = up[orig["template"]]
                old_ids = {w["id"] for w in spec["old"]}
                new_ids = {w["id"] for w in spec["new"]}
                if orig.get("edited"):
                    kept = [w for w in orig["widgets"] if w["id"] not in old_ids]
                    out = [w for w in lay["widgets"] if w["id"] not in new_ids]
                    self.assertGreater(len(kept), 0)
                    self.assertEqual(out, kept)
                qsrcs = [
                    w.get("props", {}).get("source", "")
                    for w in lay["widgets"]
                    if str(w.get("props", {}).get("source", "")).startswith("quota_")
                ]
                pools = []
                for src in qsrcs:
                    pool = src.rsplit("_", 1)[0]
                    if not pools or pools[-1] != pool:
                        pools.append(pool)
                seen = []
                for pool in pools:
                    if pool not in seen:
                        seen.append(pool)
                self.assertEqual(seen, pools_order)
                for pool in pools_order:
                    self.assertIn(f"{pool}_5h", qsrcs)
                    self.assertIn(f"{pool}_tuan", qsrcs)
        # Chay lan hai khong doi gi them
        snap = copy.deepcopy(cfg)
        TS.fill_cfg(cfg)
        self.assertEqual(cfg, snap)

    def test_fixed_quota_sources_registered_and_water_delta(self):
        for key in (
            "quota_claude",
            "quota_claude_5h",
            "quota_claude_tuan",
            "quota_chatgpt",
            "quota_chatgpt_5h",
            "quota_chatgpt_tuan",
            "quota_chatgptbiz",
            "quota_chatgptbiz_5h",
            "quota_chatgptbiz_tuan",
            "quota_gemini",
            "quota_gemini_5h",
            "quota_gemini_tuan",
            "quota_opencode",
            "quota_opencode_5h",
            "quota_opencode_tuan",
            "quota_opencode_thang",
        ):
            self.assertIn(key, TS._SOURCE_BASE)
            self.assertEqual(TS._SOURCE_BASE[key][2], "AI")
            self.assertNotIn("opencode", TS._SOURCE_BASE[key][0].lower())
        self.assertIn("DeepSeek", TS._SOURCE_BASE["quota_opencode_thang"][0])
        self.assertIn("GPT Plus", TS._SOURCE_BASE["quota_chatgpt_5h"][0])
        self.assertIn("GPT Biz", TS._SOURCE_BASE["quota_chatgptbiz_tuan"][0])
        self.assertIn("water_delta", TS._SOURCE_BASE)

    def test_quota_default_paths_and_fallback(self):
        with mock.patch.object(quota.os, "name", "posix"):
            self.assertIsNone(quota.default_state_path())
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(
            os.environ, {"COMPUTERNAME": "Test-PC", quota.STATE_ROOT_ENV: r"\\nas\share\quota-tray\state;Z:\quota-tray\state"}
        ):
            primary = quota.default_state_path()
            self.assertIsNotNone(primary)
            self.assertTrue(primary.startswith("\\\\nas\\share\\"), primary)
            self.assertTrue(primary.endswith(os.sep + "test-pc" + os.sep + "state.json"))
            paths = quota.state_paths()
            self.assertEqual(paths[0], primary)
            self.assertEqual(len(paths), 2)
            self.assertIn("z:", paths[1].lower())
            # override trong cfg
            self.assertEqual(quota.state_paths(r"D:\custom\state.json"), [r"D:\custom\state.json"])
        with mock.patch.object(quota.os, "name", "nt"), mock.patch.dict(os.environ, {}, clear=True):
            self.assertIsNone(quota.default_state_path())

    def test_quota_fixture(self):
        quota.clear_cache()
        block = quota.load(FIXTURE, now=datetime(2026, 12, 13, 12, 25, tzinfo=timezone.utc))
        self.assertIsNotNone(block)
        self.assertFalse(block["stale"])
        self.assertEqual([p["id"] for p in block["pools"]], ["claude", "chatgpt", "chatgptbiz", "gemini", "opencode"])
        self.assertEqual([p["name"] for p in block["pools"]], ["Claude", "GPT Plus", "GPT Biz", "Gemini", "DeepSeek"])
        self.assertEqual([b["left"] for b in block["pools"][0]["buckets"]], [54.0, 64.0])
        self.assertEqual([b["left"] for b in block["pools"][1]["buckets"]], [84.0, 46.0])
        self.assertEqual([b["left"] for b in block["pools"][2]["buckets"]], [16.0, 76.0])
        self.assertEqual([b["left"] for b in block["pools"][3]["buckets"]], [93.7, 98.2])
        self.assertEqual([b["left"] for b in block["pools"][4]["buckets"]], [99.0, 99.0, 100.0])
        self.assertIsNone(quota.load(os.path.join(ROOT, "tests", "fixtures", "khong-co.json")))
        # stale
        old = quota.load(FIXTURE, now=datetime(2026, 12, 13, 12, 40, tzinfo=timezone.utc))
        self.assertTrue(old["stale"])
        quota.clear_cache()

    def test_quota_stale_marks_screen(self):
        """Quota-tray ngừng ghi: số cũ phải mờ + nhãn "cũ", và màn phải vẽ lại dù số không đổi."""

        class FakeCtrl:
            cfg = {"turzx": {"quota_state": FIXTURE}}

        def block(stale):
            return {"stale": stale, "pools": [{"id": "claude", "name": "Claude", "buckets": [{"label": "5h", "left": 80.0}]}]}

        with mock.patch.object(TS.quota, "load", return_value=block(True)):
            old, reg = TS.DataFeed(FakeCtrl()).build(now=100.0)
        with mock.patch.object(TS.quota, "load", return_value=block(False)):
            fresh, _ = TS.DataFeed(FakeCtrl()).build(now=100.0)
        self.assertTrue(old["quota_stale"])
        self.assertFalse(fresh["quota_stale"])
        self.assertNotIn("quota_stale", reg)  # cờ nội bộ, không hiện trong danh sách nguồn
        self.assertEqual(old["quota_claude_5h"], fresh["quota_claude_5h"])

        green = (0x3F, 0xB9, 0x50)
        for wtype, props in (("bar", {}), ("value", {"size": 60}), ("gauge", {})):
            props = {"source": "quota_claude_5h", "label": "5h", "color": "#3fb950", "warn": 50, "hot": 20, "invert_threshold": True, **props}
            lay = {"orient": "landscape", "background": {"type": "color", "value": "#000000"},
                   "widgets": [{"id": "q", "type": wtype, "x": 0, "y": 0, "w": 300, "h": 200, "z": 0, "props": props}]}
            lay = TS.normalize_layout("t", lay)
            self.assertNotEqual(TS.render_key(lay, old, None, 1.0), TS.render_key(lay, fresh, None, 1.0), wtype)
            seen = []
            real = TS._widget_label
            with mock.patch.object(TS, "_widget_label", side_effect=lambda *a: seen.append(real(*a)) or seen[-1]):
                im_old = TS.render(lay, old, None, (300, 200), t=1.0)
                im_new = TS.render(lay, fresh, None, (300, 200), t=1.0)
            self.assertEqual(seen.count("5h · cũ"), 1, wtype)  # chỉ khung số cũ có nhãn
            self.assertIn(green, {c for _, c in im_new.getcolors(1 << 20)}, wtype)
            self.assertNotIn(green, {c for _, c in im_old.getcolors(1 << 20)}, wtype)

        # nguồn khác không bị ảnh hưởng khi quota cũ
        cpu = TS.normalize_layout("t", {"orient": "landscape", "background": {"type": "color", "value": "#000000"},
            "widgets": [{"id": "c", "type": "bar", "x": 0, "y": 0, "w": 300, "h": 80, "z": 0, "props": {"source": "cpu_load"}}]})
        a, b = {"cpu_load": 40.0, "quota_stale": True}, {"cpu_load": 40.0, "quota_stale": False}
        self.assertEqual(TS.render_key(cpu, a, None, 1.0), TS.render_key(cpu, b, None, 1.0))
        self.assertEqual(TS.render(cpu, a, None, (300, 80), t=1.0).tobytes(), TS.render(cpu, b, None, (300, 80), t=1.0).tobytes())

    def test_quota_datafeed_sources(self):
        class Hub:
            def __init__(self, data):
                self._d = data

            def read(self):
                return dict(self._d)

        class FakeCtrl:
            def __init__(self, hub_data):
                self.cfg = {"turzx": {"quota_state": FIXTURE}}
                self.applied = {}
                self._fan_snap = []
                self._gpu_sample = {}
                self._cpu_temp = None
                self._cpu_clock = None
                self.hub = Hub(hub_data)

            def _get_hub(self):
                return self.hub

            def _ssd_reader(self):
                return None

        hub_data = {
            "[HWiNFO] ASUS ROG LEAKSHIELD / Lưu lượng": (42.5, "l/h"),
            "[HWiNFO] ASUS ROG CROSSHAIR X870E GLACIAL (Nuvoton NCT6701D) / T_Sensor": (32.0, "°C"),
            "[HWiNFO] ASUS ROG CROSSHAIR X870E GLACIAL (Nuvoton NCT6701D) / W_PUMP+": (3629.0, "RPM"),
        }
        feed = TS.DataFeed(FakeCtrl(hub_data))
        data, reg = feed.build(now=100.0)
        self.assertEqual(data["quota_claude"], 54.0)
        self.assertEqual(data["quota_chatgpt"], 84.0)
        self.assertEqual(data["quota_chatgpt_tuan"], 46.0)
        self.assertEqual(data["quota_chatgptbiz"], 16.0)
        self.assertEqual(data["quota_chatgptbiz_tuan"], 76.0)
        self.assertEqual(data["quota_gemini"], 93.7)
        self.assertEqual(data["quota_opencode"], 99.0)
        self.assertEqual(data["quota_opencode_thang"], 100.0)
        self.assertEqual(data["water_temp"], 32.0)
        self.assertEqual(data["water_flow"], 42.5)
        self.assertEqual(data["pump_rpm"], 3629.0)
        self.assertNotIn("hwinfo_leak_1", data)  # flow/temp đã gộp vào water_*
        keys = [s["key"] for s in feed.sources(now=100.0)]
        for k in ("quota_claude", "quota_chatgpt", "quota_chatgptbiz", "quota_gemini", "quota_opencode",
                  "water_temp", "water_flow", "pump_rpm", "cpu_temp", "gpu_temp", "ram_temp", "disk_temp",
                  "fps", "net_rx", "disk_read"):
            self.assertIn(k, keys)
        # thiếu file -> nguồn quota None (nhưng mọi khoá cố định vẫn có mặt)
        ctrl2 = FakeCtrl({})
        ctrl2.cfg = {"turzx": {"quota_state": os.path.join(ROOT, "tests", "fixtures", "khong-co.json")}}
        d2, reg2 = TS.DataFeed(ctrl2).build(now=100.0)
        for qk in (
            "quota_claude",
            "quota_claude_5h",
            "quota_claude_tuan",
            "quota_chatgpt",
            "quota_chatgpt_5h",
            "quota_chatgpt_tuan",
            "quota_chatgptbiz",
            "quota_chatgptbiz_5h",
            "quota_chatgptbiz_tuan",
            "quota_gemini",
            "quota_gemini_5h",
            "quota_gemini_tuan",
            "quota_opencode",
            "quota_opencode_5h",
            "quota_opencode_tuan",
            "quota_opencode_thang",
        ):
            self.assertIn(qk, d2)
            self.assertIsNone(d2[qk])
            self.assertEqual(reg2[qk]["group"], "AI")

        # water_delta = cpu_temp - water_temp
        hub_delta = {
            "[Tổng hợp] CPU Package (Tctl/Tdie)": (58.5, "°C"),
            "[HWiNFO] ASUS ROG CROSSHAIR X870E GLACIAL (Nuvoton NCT6701D) / T_Sensor": (32.0, "°C"),
        }
        d3, _ = TS.DataFeed(FakeCtrl(hub_delta)).build(now=100.0)
        self.assertEqual(d3["water_delta"], 26.5)

    def test_datafeed_fan_labels_from_cfg(self):
        class Hub:
            def read(self):
                return {}

        class FakeCtrl:
            def __init__(self):
                self.cfg = {"turzx": {}}
                self.applied = {"mb_fan": {"channels": {
                    "0": {"label": "Quạt case", "pump": False, "spot": "cha_fan1"},
                    "6": {"label": "Pump DDC", "pump": True, "spot": "w_pump1"},
                }}}
                self._fan_snap = [
                    {"id": "0", "idx": 0, "hw_name": "Fan #1", "rpm": 900.0, "pwm": 40.0},
                    {"id": "6", "idx": 6, "hw_name": "Fan #7", "rpm": 3200.0, "pwm": 65.0},
                ]
                self._gpu_sample = {}
                self._cpu_temp = None
                self._cpu_clock = None

            def _get_hub(self):
                return Hub()

            def _ssd_reader(self):
                return None

        feed = TS.DataFeed(FakeCtrl())
        data, reg = feed.build(now=100.0)
        self.assertEqual(data["fan_0"], 900.0)
        self.assertEqual(data["fan_6"], 3200.0)
        self.assertEqual(reg["fan_0"]["label"], "Quạt case")
        self.assertEqual(reg["fan_6"]["label"], "Pump DDC")
        self.assertEqual(data["pump_rpm"], 3200.0)
        self.assertEqual(data["pump_pwm"], 65.0)

    def test_history_ring_max_10_minutes(self):
        h = TS.History()
        self.assertEqual(h.maxlen, 600)
        for i in range(700):
            h.append("cpu_temp", float(i))
        vals = h.values("cpu_temp")
        self.assertEqual(len(vals), 600)
        self.assertEqual(vals[0], 100.0)
        self.assertEqual(vals[-1], 699.0)
        self.assertEqual(TS.graph_sources({"widgets": [{"type": "graph", "props": {"source": "x"}}]}), ["x"])

    def test_transport_image_sizes_and_rotate(self):
        land = Image.new("RGB", (1280, 720), (1, 2, 3))
        port = Image.new("RGB", (720, 1280), (1, 2, 3))
        for r in (0, 90, 180, 270):
            self.assertEqual(TS.transport_image(land, r).size, (1280, 720), r)
            self.assertEqual(TS.transport_image(port, r).size, (1280, 720), r)
        # ảnh dọc giữ đúng chiều khi panel nhận: chấm đỏ góc trên-trái ảnh dọc -> sau khi
        # xoay 90 CCW để gửi 1280x720, điểm đó nằm góc dưới-trái transport.
        mark = Image.new("RGB", (720, 1280), (0, 0, 0))
        mark.putpixel((0, 0), (255, 0, 0))
        tr = TS.transport_image(mark, 0)
        self.assertEqual(tr.size, (1280, 720))
        # ROTATE_90 (90 CCW) đưa (0,0) -> (0, 719)
        self.assertEqual(tr.getpixel((0, 719))[0], 255)

    def test_default_video_and_ffmpeg_detection(self):
        self.assertTrue(os.path.isfile(TS.DEFAULT_VIDEO_PATH))
        self.assertTrue(os.path.isfile(os.path.join(ROOT, "turzx", "assets", "bg_rog.h264")))
        self.assertIn("BeVietnamPro-Regular", TS.fonts())
        # layout video mặc định tìm ra file
        goc = TS.templates()[0]["layout"]
        self.assertTrue(TS.layout_video_path(goc))
        self.assertIsNone(TS.layout_video_path({"background": {"type": "color", "value": "#000"}}))

    def test_runner_busy_retry_and_frame_dedup(self):
        log = []
        state = {"busy": 2, "screens": []}

        class DeviceBusy(Exception):
            pass

        class FakeScreen:
            def __init__(self):
                self.opened = 0
                self.shows = []
                self.brightness_levels = []
                self.closed = 0
                state["screens"].append(self)

            def open(self):
                if state["busy"] > 0:
                    state["busy"] -= 1
                    raise DeviceBusy("TURZX.exe đang giữ")
                self.opened += 1
                return "turzx_test"

            def brightness(self, level):
                self.brightness_levels.append(level)

            def show_landscape(self, img, fmt="jpeg", quality=90):
                self.shows.append((fmt, img.size, img.mode))

            def clear_overlay(self):
                self.cleared = getattr(self, "cleared", 0) + 1

            def close(self):
                self.closed += 1

        class Hub:
            def read(self):
                return {}

        class FakeCtrl:
            def __init__(self):
                layout = _layout_with(
                    {"id": "w", "type": "value", "x": 20, "y": 20, "w": 300, "h": 120,
                     "props": {"source": "cpu_temp", "decimals": 0}}, "landscape"
                )
                self.turzx = {"enabled": True, "brightness": 65, "rotate": 0, "fps": 10,
                              "active": "a", "layouts": {"a": layout}}
                TS.fill_cfg({"turzx": self.turzx})
                self.cfg = {"turzx": self.turzx}
                self.applied = {"turzx": copy.deepcopy(self.turzx)}
                self._fan_snap = []
                self._gpu_sample = {}
                self._cpu_temp = 50.0
                self._cpu_clock = None
                self._turzx_feed = None
                self.hub = Hub()

            def _get_hub(self):
                return self.hub

            def _ssd_reader(self):
                return None

        ctrl = FakeCtrl()
        runner = TS.TurzxRunner(ctrl, log=log.append, device_factory=lambda: FakeScreen())
        with mock.patch.object(TS, "RETRY_SECONDS", 0.05):
            runner.start()
            try:
                deadline = time.time() + 1.5
                while time.time() < deadline and not (state["screens"] and state["screens"][-1].shows):
                    time.sleep(0.02)
                time.sleep(0.15)
            finally:
                runner.stop()
        self.assertTrue(any("Màn đang bị chương trình khác giữ" in m for m in log), log)
        self.assertEqual(len(state["screens"]), 3)
        shown = state["screens"][-1]
        self.assertEqual(shown.opened, 1)
        self.assertEqual(shown.brightness_levels, [65])
        self.assertEqual(getattr(shown, "cleared", 0), 1)  # che do frames xoa lop PNG cua stream
        self.assertGreaterEqual(len(shown.shows), 1)
        self.assertEqual(shown.shows[0][0], "jpeg")
        self.assertEqual(shown.shows[0][1], (1280, 720))
        self.assertEqual(len(shown.shows), 1)  # dữ liệu/khung không đổi -> không gửi lại
        self.assertGreaterEqual(shown.closed, 1)

    def test_runner_stream_mode(self):
        log = []

        class FakeScreen:
            def __init__(self):
                self.opened = 0
                self.stream_started = 0
                self.fed = 0
                self.overlays = []
                self.closed = 0

            def open(self):
                self.opened += 1
                return "turzx_test"

            def brightness(self, level):
                pass

            def start_stream(self, fps=25, brightness=None):
                self.stream_started += 1
                return 202752

            def feed(self, chunk, last=False):
                self.fed += 1
                time.sleep(0.01)
                return 0

            def stream_status(self):
                return 0

            def show_landscape(self, img, fmt="jpeg", quality=90):
                self.overlays.append((fmt, img.size, img.mode))

            def close(self):
                self.closed += 1

        class Hub:
            def read(self):
                return {}

        class FakeCtrl:
            def __init__(self):
                goc = TS.templates()[0]["layout"]
                self.turzx = {"enabled": True, "brightness": 70, "rotate": 0, "fps": 2,
                              "active": "goc", "layouts": {"goc": goc}}
                TS.fill_cfg({"turzx": self.turzx})
                self.cfg = {"turzx": self.turzx}
                self.applied = {"turzx": copy.deepcopy(self.turzx)}
                self._fan_snap = []
                self._gpu_sample = {}
                self._cpu_temp = None
                self._cpu_clock = None
                self._turzx_feed = None

            def _get_hub(self):
                return Hub()

            def _ssd_reader(self):
                return None

        screen = FakeScreen()
        runner = TS.TurzxRunner(FakeCtrl(), log=log.append, device_factory=lambda: screen)
        runner.start()
        try:
            deadline = time.time() + 2.0
            while time.time() < deadline and not (screen.overlays and screen.fed > 0):
                time.sleep(0.02)
            time.sleep(0.05)
        finally:
            runner.stop()
        self.assertEqual(screen.stream_started, 1)
        self.assertGreater(screen.fed, 0)
        self.assertGreaterEqual(len(screen.overlays), 1)
        self.assertEqual(screen.overlays[0][0], "png")
        self.assertEqual(screen.overlays[0][1], (1280, 720))
        self.assertEqual(screen.overlays[0][2], "RGBA")
        self.assertGreaterEqual(screen.closed, 1)


class TestApiDraftApply(unittest.TestCase):
    def _controller(self):
        import rog_lcd as RL
        import astryx_api as GA

        saved = []
        patcher = mock.patch.multiple(
            RL,
            load_config=mock.Mock(return_value=copy.deepcopy(RL.DEFAULT_CONFIG)),
            save_config=mock.Mock(side_effect=lambda cfg: saved.append(copy.deepcopy(cfg))),
        )
        patcher.start()
        self.addCleanup(patcher.stop)
        ctrl = GA.AstryxController()
        ctrl.turzx_runner.start = lambda: None
        ctrl.turzx_runner.restart = lambda: None
        return ctrl, saved

    def test_draft_apply_and_layout_actions(self):
        ctrl, saved = self._controller()
        self.assertFalse(ctrl.gpu.is_open)
        self.assertIn("turzx", ctrl.cfg)
        self.assertIn("turzx", ctrl.applied)
        # mặc định điền 4 mẫu
        self.assertGreaterEqual(len(ctrl.cfg["turzx"]["layouts"]), 4)
        self.assertEqual(ctrl.cfg["turzx"]["active"], "goc")
        # chỉ sửa nháp (khong cham layouts -> khong dat edited)
        res = ctrl.turzx_save({"rotate": 90, "brightness": 55, "fps": 5})
        self.assertTrue(res["ok"])
        self.assertFalse(ctrl.cfg["turzx"]["layouts"]["goc"].get("edited"))
        self.assertEqual(ctrl.cfg["turzx"]["rotate"], 90)
        self.assertEqual(ctrl.cfg["turzx"]["brightness"], 55)
        self.assertEqual(ctrl.applied["turzx"]["rotate"], 0)
        self.assertEqual(ctrl.applied["turzx"]["brightness"], 80)
        # áp dụng -> chép sang applied + lưu file
        res = ctrl.turzx_apply()
        self.assertTrue(res["ok"])
        self.assertEqual(ctrl.applied["turzx"]["rotate"], 90)
        self.assertEqual(ctrl.applied["turzx"]["brightness"], 55)
        self.assertTrue(saved)
        self.assertEqual(saved[-1]["turzx"]["rotate"], 90)

        # patch layouts: sửa bố cục hiện tại -> đặt cờ edited=True, giữ template/rev
        layout = copy.deepcopy(ctrl.cfg["turzx"]["layouts"]["goc"])
        layout["name"] = "Đã sửa"
        layout["widgets"].append({"id": "new", "type": "text", "x": 10, "y": 10, "w": 100, "h": 40,
                                  "props": {"text": "NEW"}})
        res = ctrl.turzx_save({"layouts": {"goc": layout}, "active": "goc"})
        self.assertTrue(res["ok"])
        self.assertTrue(ctrl.cfg["turzx"]["layouts"]["goc"].get("edited"))
        self.assertEqual(ctrl.cfg["turzx"]["layouts"]["goc"].get("template"), "goc")
        self.assertEqual(ctrl.cfg["turzx"]["layouts"]["goc"]["name"], "Đã sửa")
        self.assertTrue(any(w["id"] == "new" for w in ctrl.cfg["turzx"]["layouts"]["goc"]["widgets"]))
        self.assertNotEqual(ctrl.applied["turzx"]["layouts"]["goc"]["name"], "Đã sửa")
        # giả lập mẫu tăng rev: bố cục đã edited không bị ghi đè khi fill_cfg chạy lại
        ctrl.cfg["turzx"]["layouts"]["goc"]["rev"] = 1
        TS.fill_cfg(ctrl.cfg)
        self.assertEqual(ctrl.cfg["turzx"]["layouts"]["goc"]["name"], "Đã sửa")
        self.assertTrue(ctrl.cfg["turzx"]["layouts"]["goc"].get("edited"))

        # thêm từ mẫu
        res = ctrl.turzx_add_layout("game", name="Game riêng")
        self.assertTrue(res["ok"])
        new_id = res["id"]
        self.assertIn(new_id, ctrl.cfg["turzx"]["layouts"])
        self.assertEqual(ctrl.cfg["turzx"]["active"], new_id)
        self.assertEqual(ctrl.cfg["turzx"]["layouts"][new_id]["name"], "Game riêng")
        # nhân bản
        res = ctrl.turzx_duplicate_layout(new_id)
        self.assertTrue(res["ok"])
        dup_id = res["id"]
        self.assertNotEqual(dup_id, new_id)
        self.assertIn("bản sao", ctrl.cfg["turzx"]["layouts"][dup_id]["name"])
        self.assertEqual(ctrl.cfg["turzx"]["active"], dup_id)
        # xoá
        res = ctrl.turzx_delete_layout(new_id)
        self.assertTrue(res["ok"])
        self.assertNotIn(new_id, ctrl.cfg["turzx"]["layouts"])
        # xoá hết đến còn 1 -> không cho xoá bố cục cuối
        while len(ctrl.cfg["turzx"]["layouts"]) > 1:
            lid = next(iter(ctrl.cfg["turzx"]["layouts"]))
            self.assertTrue(ctrl.turzx_delete_layout(lid)["ok"])
        last = next(iter(ctrl.cfg["turzx"]["layouts"]))
        res = ctrl.turzx_delete_layout(last)
        self.assertFalse(res["ok"])
        self.assertIn("error", res)

    def test_api_meta_preview_sources_templates(self):
        ctrl, _saved = self._controller()

        class Hub:
            def read(self):
                return {"[HWiNFO] ASUS ROG LEAKSHIELD / Lưu lượng": (12.5, "l/h")}

        ctrl._get_hub = lambda: Hub()
        ctrl.cfg["turzx"]["quota_state"] = FIXTURE
        info = ctrl.turzx_info()
        self.assertTrue(info["ok"])
        self.assertEqual(info["native"], [720, 1280])
        self.assertEqual(info["fps_max"], TS.FPS_MAX)
        self.assertIn("connected", info)
        self.assertIn("video", info)
        self.assertIn("video_convert", info)
        types = ctrl.turzx_widget_types()
        self.assertTrue({w["type"] for w in types} >= {"text", "value", "gauge", "bar", "graph", "clock", "image", "rect"})
        srcs = ctrl.turzx_sources()
        keys = {s["key"]: s for s in srcs}
        self.assertIn("water_flow", keys)
        self.assertEqual(keys["water_flow"]["value"], 12.5)
        self.assertEqual(keys["quota_claude"]["value"], 54.0)
        self.assertEqual(keys["water_flow"]["group"], "Nước")
        tpls = ctrl.turzx_templates()
        self.assertGreaterEqual(len(tpls), 4)
        for t in tpls:
            self.assertTrue(t["png"].startswith("data:image/png;base64,"), t["id"])
            self.assertIn("name", t)
            self.assertIn("orient", t)
        prev = ctrl.turzx_preview()
        self.assertTrue(prev["ok"], prev.get("error"))
        self.assertEqual((prev["w"], prev["h"]), (1280, 720))
        self.assertTrue(prev["png"].startswith("data:image/png;base64,"))
        prev2 = ctrl.turzx_preview("doc")
        self.assertTrue(prev2["ok"])
        self.assertEqual((prev2["w"], prev2["h"]), (720, 1280))

    def test_old_gpu_apis_safe_and_no_aorus_autostart(self):
        ctrl, _saved = self._controller()
        self.assertFalse(ctrl.gpu.is_open)
        # không tự mở I2C AORUS khi gọi hàm khởi động cũ / rescan
        self.assertIsNone(ctrl._connect_and_restore_gpu())
        ctrl.rescan_all()
        time.sleep(0.05)
        self.assertFalse(ctrl.gpu.is_open)
        # mọi API phần cứng GPU cũ trả về an toàn, không ném lỗi
        calls = [
            lambda: ctrl.vga_lcd_set_mode(1),
            lambda: ctrl.vga_lcd_power(True),
            lambda: ctrl.vga_lcd_apply_dash(0x81, 3),
            lambda: ctrl.vga_lcd_set_feed(True),
            lambda: ctrl.vga_lcd_apply_carousel([0, 3], 5),
            lambda: ctrl.vga_lcd_upload("text", {"text": "X"}),
            lambda: ctrl.vga_lcd_save_flash(),
            lambda: ctrl.vga_lcd_recover(),
            lambda: ctrl.vga_led_apply(),
            lambda: ctrl.vga_led_identify(0),
        ]
        for fn in calls:
            res = fn()
            self.assertIsInstance(res, dict)
            self.assertFalse(res.get("ok"), res)
            self.assertIn("error", res)
        self.assertFalse(ctrl.gpu.is_open)
        # các API chỉ sửa cfg vẫn an toàn
        self.assertTrue(ctrl.vga_lcd_save({"text": "ABC"})["ok"])
        self.assertTrue(ctrl.vga_led_save({"rgb_mode": "Static"})["ok"])
        self.assertTrue(ctrl.vga_led_all_off()["ok"])
        res = ctrl.vga_lcd_pick_file("image")  # không có cửa sổ -> cancelled
        self.assertIn("ok", res)
        self.assertFalse(ctrl.gpu.is_open)
        # trạng thái/télémét có mục turzx, không bật AORUS
        tel = ctrl.get_telemetry()
        self.assertIn("turzx", tel)
        self.assertIn("turzx", tel["status"])
        self.assertFalse(tel["status"]["vga_lcd"]["ok"])
        self.assertFalse(tel["vga_feed_running"])


class TestRogSuite(unittest.TestCase):
    ROG_IDS = (
        "rog",
        "rog_strix",
        "rog_strix_doc",
        "rog_glacial",
        "rog_glacial_doc",
        "rog_astral",
        "rog_astral_doc",
    )

    def test_new_props_render_without_error(self):
        # rect: chamfer_corners, skew, fill2+gradient, pattern, glow, accent_line, prism
        for corners in ("all", "tl_br", "tr_bl", "tr", "bl"):
            w = {
                "id": "r",
                "type": "rect",
                "x": 30,
                "y": 30,
                "w": 260,
                "h": 120,
                "props": {
                    "fill": "#120a0e",
                    "fill2": "#1f1018",
                    "gradient": "diagonal",
                    "alpha": 220,
                    "chamfer": 16,
                    "chamfer_corners": corners,
                    "outline": "#ff0a2b",
                    "border_width": 2,
                    "glow": 3,
                    "accent_line": "top",
                    "accent_color": "#ff0a2b",
                },
            }
            img = TS.render(_layout_with(w), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
            self.assertEqual(img.size, (1280, 720))

        for pat in ("stripes", "hex", "grid", "brushed"):
            for grad in ("horizontal", "vertical", "diagonal"):
                for aline in ("top", "bottom", "left"):
                    w = {
                        "id": "rp",
                        "type": "rect",
                        "x": 40,
                        "y": 40,
                        "w": 220,
                        "h": 90,
                        "props": {
                            "fill": "#13151c",
                            "fill2": "#202430",
                            "gradient": grad,
                            "skew": 12,
                            "pattern": pat,
                            "pattern_color": "#ffffff",
                            "pattern_alpha": 24,
                            "pattern_spacing": 12,
                            "outline": "prism",
                            "border_width": 2,
                            "glow": 2,
                            "accent_line": aline,
                            "accent_color": "prism",
                        },
                    }
                    img = TS.render(_layout_with(w), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
                    self.assertEqual(img.size, (1280, 720))

        # text: glow + glow_color + letter_spacing + prism
        wt = {
            "id": "t",
            "type": "text",
            "x": 40,
            "y": 40,
            "w": 360,
            "h": 64,
            "props": {
                "text": "ROG // ASTRAL",
                "size": 32,
                "font": "ChakraPetch-Bold",
                "color": "#ffffff",
                "glow": 3,
                "glow_color": "#ff0a2b",
                "letter_spacing": 4,
            },
        }
        img_t = TS.render(_layout_with(wt), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
        self.assertNotEqual(img_t.tobytes(), Image.new("RGB", (1280, 720), (5, 7, 12)).tobytes())

        # gauge: style=segments, segments, glow, prism & color="prism"
        for gprops in (
            {"source": "cpu_temp", "style": "segments", "segments": 24, "glow": 3, "color": "#ff0a2b"},
            {"source": "gpu_temp", "style": "segments", "segments": 20, "glow": 2, "prism": True},
            {"source": "gpu_temp", "style": "arc", "glow": 3, "color": "prism"},
        ):
            wg = {"id": "g", "type": "gauge", "x": 40, "y": 40, "w": 200, "h": 200, "props": gprops}
            im = TS.render(_layout_with(wg), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
            self.assertEqual(im.size, (1280, 720))

        # bar: segments + skew + prism + vertical segments
        for bprops in (
            {"source": "cpu_load", "style": "segments", "segments": 16, "skew": 8, "color": "#ff0a2b"},
            {"source": "gpu_load", "style": "segments", "segments": 12, "skew": -6, "prism": True},
            {"source": "ram_load", "style": "solid", "skew": 8, "color": "prism"},
            {"source": "ram_load", "direction": "vertical", "style": "segments", "segments": 10, "prism": True},
        ):
            bw, bh = (80, 220) if bprops.get("direction") == "vertical" else (320, 64)
            wb = {"id": "b", "type": "bar", "x": 40, "y": 40, "w": bw, "h": bh, "props": bprops}
            im = TS.render(_layout_with(wb), SAMPLE_DATA, SAMPLE_HISTORY, (1280, 720), t=0.0)
            self.assertEqual(im.size, (1280, 720))

        # value: prism + glow; vuot nguong hot doi sang mau hot
        wv = {
            "id": "v",
            "type": "value",
            "x": 40,
            "y": 40,
            "w": 260,
            "h": 110,
            "props": {"source": "cpu_temp", "size": 60, "prism": True, "glow": 2, "warn": 80, "hot": 90},
        }
        im_norm = TS.render(_layout_with(wv), {"cpu_temp": 55.0}, {}, (1280, 720), t=0.0)
        im_hot = TS.render(_layout_with(wv), {"cpu_temp": 95.0}, {}, (1280, 720), t=0.0)
        self.assertNotEqual(im_norm.tobytes(), im_hot.tobytes())

    def test_legacy_plain_rect_pixel_identical(self):
        from PIL import ImageDraw

        # So sanh tung pixel giua TS.render cho rect tron cu va reference PIL thu cong
        TS.clear_rect_cache()
        rect = {
            "id": "r_old",
            "type": "rect",
            "x": 50,
            "y": 60,
            "w": 300,
            "h": 140,
            "z": 0,
            "props": {"fill": "#102030", "alpha": 180, "radius": 16, "outline": "#3e495e", "border_width": 2},
        }
        got = TS.render(_layout_with(rect), {}, {}, (640, 360), t=0.0)

        ref = Image.new("RGBA", (640, 360), (5, 7, 12, 255))
        layer = Image.new("RGBA", (300, 140), (0, 0, 0, 0))
        d = ImageDraw.Draw(layer, "RGBA")
        d.rounded_rectangle((0, 0, 299, 139), radius=16, fill=(16, 32, 48, 180))
        d.rounded_rectangle((0, 0, 299, 139), radius=16, outline=(62, 73, 94, 255), width=2)
        ref.alpha_composite(layer, (50, 60))
        self.assertEqual(got.tobytes(), ref.convert("RGB").tobytes())

    def test_rog_templates_render_sizes_bg_sources_and_no_overlap(self):
        by_id = {t["id"]: t for t in TS.templates()}
        required_sources = {
            "cpu_temp",
            "cpu_load",
            "cpu_power",
            "cpu_clock",
            "gpu_temp",
            "gpu_load",
            "gpu_power",
            "gpu_vram",
            "ram_temp",
            "water_temp",
            "leak_pressure",
            "pump_rpm",
            "fps",
            "quota_claude_5h",
            "quota_claude_tuan",
            "quota_chatgpt_5h",
            "quota_chatgpt_tuan",
            "quota_chatgptbiz_5h",
            "quota_chatgptbiz_tuan",
            "quota_gemini_5h",
            "quota_gemini_tuan",
            "quota_opencode_5h",
            "quota_opencode_tuan",
        }
        for tid in self.ROG_IDS:
            with self.subTest(template=tid):
                self.assertIn(tid, by_id)
                t = by_id[tid]
                lay = t["layout"]
                expected_orient = "portrait" if tid.endswith("_doc") else "landscape"
                self.assertEqual(lay["orient"], expected_orient)
                size = TS.CANVAS_SIZES[expected_orient]
                cw, ch = size

                # Anh nen ROG phai ton tai trong turzx/assets/bg/ va <= 400 KB
                bg = lay["background"]
                self.assertEqual(bg["type"], "image")
                bg_path = TS.resolve_path(bg["value"])
                self.assertIsNotNone(bg_path, f"{tid}: khong tim thay anh nen {bg['value']}")
                self.assertLessEqual(os.path.getsize(bg_path), 400 * 1024, f"{tid}: anh nen > 400 KB")

                # Nguon bat buoc + nhan GPU ROG ASTRAL RTX 5080 + dong ho (+ ngay o ban doc)
                srcs = set(TS.layout_sources(lay))
                self.assertTrue(required_sources <= srcs, f"{tid} thieu nguon: {required_sources - srcs}")
                self.assertTrue(
                    "ram_used_gb" in srcs or "ram_load" in srcs,
                    f"{tid} thieu ram_used_gb/ram_load",
                )
                texts = " ".join(str(w["props"].get("text") or "") for w in lay["widgets"] if w["type"] == "text")
                self.assertIn("ROG ASTRAL RTX 5080", texts.upper())
                clocks = [w for w in lay["widgets"] if w["type"] == "clock"]
                self.assertTrue(clocks, f"{tid} thieu dong ho")
                if expected_orient == "portrait":
                    self.assertTrue(
                        any("%d" in str(w["props"].get("format") or "") for w in clocks),
                        f"{tid} ban doc thieu ngay",
                    )

                # Nhan va so quota cua theme ROG phai dung font ChakraPetch (khong dung BeVietnamPro)
                for w in lay["widgets"]:
                    wid = str(w.get("id") or "")
                    src = str((w.get("props") or {}).get("source") or "")
                    if wid.startswith("q_") or src.startswith("quota_"):
                        if w["type"] in ("text", "value"):
                            font = str((w.get("props") or {}).get("font") or "")
                            self.assertTrue(
                                font.startswith("ChakraPetch"),
                                f"{tid}.{wid} phai dung font ChakraPetch, dang dung {font!r}",
                            )

                # Le >= 16 px va KHONG chong cheo giua moi widget khong phai rect
                for w in lay["widgets"]:
                    self.assertGreaterEqual(w["x"], 16, f"{tid}.{w['id']} le trai < 16")
                    self.assertGreaterEqual(w["y"], 16, f"{tid}.{w['id']} le tren < 16")
                    self.assertLessEqual(w["x"] + w["w"], cw - 16, f"{tid}.{w['id']} le phai < 16")
                    self.assertLessEqual(w["y"] + w["h"], ch - 16, f"{tid}.{w['id']} le duoi < 16")
                non_rects = [w for w in lay["widgets"] if w["type"] != "rect"]
                for i in range(len(non_rects)):
                    a = non_rects[i]
                    for j in range(i + 1, len(non_rects)):
                        b = non_rects[j]
                        ox = a["x"] < b["x"] + b["w"] and b["x"] < a["x"] + a["w"]
                        oy = a["y"] < b["y"] + b["h"] and b["y"] < a["y"] + a["h"]
                        self.assertFalse(
                            ox and oy,
                            f"{tid}: {a['id']} chong {b['id']}",
                        )

                # Render dung kich thuoc
                img = TS.render(lay, SAMPLE_DATA, SAMPLE_HISTORY, size, overlay=False, t=1766000000.0)
                self.assertEqual(img.size, size)
                self.assertEqual(img.mode, "RGB")

    def test_template_rev_3_upgrades_unmodified_rog_and_keeps_edited(self):
        self.assertGreaterEqual(TS.TEMPLATE_REV, 3)
        old_rog = {
            "name": "ROG Đỏ Đen",
            "orient": "landscape",
            "template": "rog",
            "rev": 2,
            "background": {"type": "color", "value": "#080608"},
            "widgets": [{"id": "old", "type": "text", "x": 16, "y": 16, "w": 120, "h": 40, "props": {"text": "OLD"}}],
        }
        edited_rog = {
            "name": "ROG đã sửa",
            "orient": "landscape",
            "template": "rog",
            "rev": 2,
            "edited": True,
            "background": {"type": "color", "value": "#080608"},
            "widgets": [{"id": "mine", "type": "text", "x": 16, "y": 16, "w": 120, "h": 40, "props": {"text": "MINE"}}],
        }
        cfg = {"turzx": {"active": "rog", "layouts": {"rog": old_rog, "rog_edit": edited_rog}}}
        t = TS.fill_cfg(cfg)
        self.assertEqual(t["layouts"]["rog"]["rev"], TS.TEMPLATE_REV)
        self.assertEqual(t["layouts"]["rog"]["background"]["type"], "image")
        self.assertIn("leak_pressure", TS.layout_sources(t["layouts"]["rog"]))
        self.assertEqual(t["layouts"]["rog_edit"]["name"], "ROG đã sửa")
        self.assertEqual(t["layouts"]["rog_edit"]["widgets"][0]["id"], "mine")
        self.assertTrue(t["layouts"]["rog_edit"]["edited"])

    def test_rect_cache_avoids_redrawing_pattern(self):
        TS.clear_rect_cache()
        rect = {
            "id": "rc",
            "type": "rect",
            "x": 20,
            "y": 20,
            "w": 360,
            "h": 180,
            "props": {
                "fill": "#120a0e",
                "alpha": 220,
                "chamfer": 16,
                "chamfer_corners": "tl_br",
                "pattern": "stripes",
                "pattern_color": "#ff0a2b",
                "pattern_alpha": 20,
                "pattern_spacing": 14,
                "outline": "#ff0a2b",
                "border_width": 2,
                "glow": 3,
            },
        }
        lay = _layout_with(rect)
        with mock.patch.object(TS, "_draw_rect_pattern", wraps=TS._draw_rect_pattern) as spy:
            img1 = TS.render(lay, {}, {}, (1280, 720), t=0.0)
            self.assertEqual(spy.call_count, 1)
            img2 = TS.render(lay, {}, {}, (1280, 720), t=1.0)
            # Lan render thu 2 dung cache rect -> khong ve lai hoa tiet
            self.assertEqual(spy.call_count, 1)
            self.assertEqual(img1.tobytes(), img2.tobytes())
            # Doi prop -> cache miss -> ve lai
            lay2 = copy.deepcopy(lay)
            lay2["widgets"][0]["props"]["pattern"] = "hex"
            TS.render(lay2, {}, {}, (1280, 720), t=2.0)
            self.assertEqual(spy.call_count, 2)


if __name__ == "__main__":
    unittest.main()
