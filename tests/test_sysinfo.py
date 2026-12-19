"""Test sysinfo: doc cau hinh may, ghep vao rig.json, lam sach ten CPU."""

from __future__ import annotations

import copy
import json
import os
import sys
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import sysinfo

RIG_PATH = os.path.join(ROOT, "assets", "rig.json")

# So do tren may that (WMI/registry/display) - khong goi WMI that.
INFO = {
    "cpu": {"name": "Ryzen 9 9950X3D", "cores": 16, "threads": 32},
    "board": {"maker": "ASUSTeK COMPUTER INC.", "product": "ROG CROSSHAIR X870E GLACIAL"},
    "ram": {
        "total_gb": 32,
        "speed_mts": 6000,
        "type": "DDR5",
        "modules": [
            {"maker": "Colorful", "part": "CV16G6600D5VP34S", "gb": 16},
            {"maker": "Colorful", "part": "CV16G6600D5VP34S", "gb": 16},
        ],
    },
    "gpu": {"name": "NVIDIA GeForce RTX 5080", "vram_gb": 16},
    "displays": [
        {"name": "Q27G4ZD", "w": 2560, "h": 1440, "hz": 280, "inch": 27, "primary": True},
        {"name": "RTK FHD HDR", "w": 1920, "h": 1080, "hz": 60, "inch": 15, "primary": False},
    ],
    "ts": 1700000000,
}


def load_manual():
    with open(RIG_PATH, "r", encoding="utf-8") as f:
        return json.load(f)


def item_map(rig):
    return {it[0]: it for it in rig["items"]}


class TestSysinfo(unittest.TestCase):
    def test_build_rig_measured(self):
        manual = load_manual()
        rig = sysinfo.build_rig(manual, copy.deepcopy(INFO))
        self.assertEqual(rig["title"], manual["title"])
        self.assertEqual(rig["subtitle"], manual["subtitle"])
        self.assertEqual([it[0] for it in rig["items"]], [it[0] for it in manual["items"]])
        items = item_map(rig)
        self.assertEqual(items["CPU"][1], "AMD Ryzen 9 9950X3D")
        self.assertEqual(items["CPU"][2], "16C / 32T")
        self.assertEqual(items["MAINBOARD"][1], "ROG Crosshair X870E Glacial")
        self.assertEqual(items["MAINBOARD"][2], 'ASUS  |  AM5  |  5" LCD')
        self.assertEqual(items["GPU"][1], "ROG Astral RTX 5080")
        self.assertEqual(items["GPU"][2], "16 GB GDDR7  |  Block nước")
        self.assertEqual(items["MEMORY"][1], "Colorful 32 GB (2 x 16 GB)")
        self.assertEqual(items["MEMORY"][2], "DDR5-6000  |  CV16G6600D5VP34S")
        self.assertEqual(items["DISPLAY"][1], '27" QHD 280 Hz')
        self.assertEqual(items["DISPLAY"][2], "Q27G4ZD  |  2560 x 1440")
        self.assertEqual(items["COOLING"], item_map(manual)["COOLING"])
        self.assertEqual(items["SCREEN"], item_map(manual)["SCREEN"])
        self.assertEqual(rig["badges"], ["9950X3D", "32 GB DDR5-6000", "RTX 5080", "Custom loop"])
        self.assertEqual(rig["auto"], {
            "ts": 1700000000,
            "fields": ["CPU", "MAINBOARD", "GPU", "MEMORY", "DISPLAY"],
        })

    def test_prefer_manual(self):
        self.assertTrue(sysinfo._prefer_manual(
            "GPU", "ROG Astral RTX 5080", "NVIDIA GeForce RTX 5080"))
        self.assertFalse(sysinfo._prefer_manual(
            "GPU", "ROG Astral RTX 4090", "NVIDIA GeForce RTX 5080"))
        self.assertTrue(sysinfo._prefer_manual(
            "CPU", "AMD Ryzen 9 9950X3D", "AMD Ryzen 9 9950X3D"))
        self.assertTrue(sysinfo._prefer_manual(
            "MAINBOARD", "ROG Crosshair X870E Glacial", "ROG Crosshair X870E Glacial"))

    def test_manual_name_replaced_when_hardware_changes(self):
        manual = load_manual()
        for it in manual["items"]:
            if it[0] == "GPU":
                it[1] = "ROG Astral RTX 4090"
                it[2] = "16 GB GDDR7  |  Block nước"
        rig = sysinfo.build_rig(manual, copy.deepcopy(INFO))
        items = item_map(rig)
        self.assertEqual(items["GPU"][1], "NVIDIA GeForce RTX 5080")
        self.assertEqual(rig["badges"][2], "RTX 5080")

    def test_label_resolution(self):
        self.assertEqual(sysinfo.label_resolution(1920, 1080), "FHD")
        self.assertEqual(sysinfo.label_resolution(2560, 1440), "QHD")
        self.assertEqual(sysinfo.label_resolution(3440, 1440), "UWQHD")
        self.assertEqual(sysinfo.label_resolution(3840, 2160), "4K")
        self.assertEqual(sysinfo.label_resolution(5120, 2160), "5K2K")
        self.assertEqual(sysinfo.label_resolution(1280, 720), "1280 x 720")

    def test_clean_cpu_name(self):
        self.assertEqual(
            sysinfo.clean_cpu_name("AMD Ryzen 9 9950X3D 16-Core Processor   "),
            "Ryzen 9 9950X3D")
        self.assertEqual(
            sysinfo.clean_cpu_name("Intel(R) Core(TM) i9-14900K"),
            "Core i9-14900K")
        self.assertEqual(
            sysinfo.clean_cpu_name("  AMD Ryzen 7 7800X3D 8-Core Processor "),
            "Ryzen 7 7800X3D")

    def test_missing_fields_keep_manual(self):
        info = copy.deepcopy(INFO)
        info["gpu"] = None
        info["displays"] = []
        manual = load_manual()
        rig = sysinfo.build_rig(manual, info)
        items = item_map(rig)
        self.assertEqual(items["GPU"], item_map(manual)["GPU"])
        self.assertEqual(items["DISPLAY"], item_map(manual)["DISPLAY"])
        self.assertEqual(rig["auto"]["fields"], ["CPU", "MAINBOARD", "MEMORY"])
        self.assertEqual(rig["badges"][2], "RTX 5080")  # fallback badge thu 3 cua manual
        # Van la rig hop le, du cac item/keys.
        self.assertEqual([it[0] for it in rig["items"]], [it[0] for it in manual["items"]])
        self.assertEqual(rig["title"], manual["title"])

    def test_parse_cim_single_ram_object(self):
        sample = {
            "cpu": {"Name": "AMD Ryzen 9 9950X3D 16-Core Processor   ",
                    "NumberOfCores": 16, "NumberOfLogicalProcessors": 32},
            "board": {"Manufacturer": "ASUSTeK COMPUTER INC.",
                      "Product": "ROG CROSSHAIR X870E GLACIAL"},
            # ConvertTo-Json tra object (khong phai mang) khi chi co 1 thanh RAM.
            "ram": {"Manufacturer": "Colorful", "PartNumber": "CV16G6600D5VP34S ",
                    "Capacity": 17179869184, "Speed": 4800,
                    "ConfiguredClockSpeed": 6000, "SMBIOSMemoryType": 34},
            "gpu": {"Name": "NVIDIA GeForce RTX 5080", "AdapterRAM": 4293918720},
            "monitors": [],
            "monitor_params": [],
        }
        info = sysinfo.parse_cim(json.dumps(sample))
        self.assertEqual(info["cpu"]["name"], "Ryzen 9 9950X3D")
        self.assertEqual(info["cpu"]["cores"], 16)
        self.assertEqual(info["cpu"]["threads"], 32)
        self.assertEqual(info["board"]["maker"], "ASUSTeK COMPUTER INC.")
        self.assertEqual(info["board"]["product"], "ROG CROSSHAIR X870E GLACIAL")
        self.assertEqual(info["ram"]["total_gb"], 16)
        self.assertEqual(info["ram"]["speed_mts"], 6000)  # ConfiguredClockSpeed, khong phai Speed
        self.assertEqual(info["ram"]["type"], "DDR5")
        self.assertEqual(len(info["ram"]["modules"]), 1)
        self.assertEqual(info["ram"]["modules"][0],
                         {"maker": "Colorful", "part": "CV16G6600D5VP34S", "gb": 16})
        self.assertEqual(info["gpu"]["name"], "NVIDIA GeForce RTX 5080")

    def test_parse_cim_two_ram_and_basic_display_skip(self):
        sample = {
            "ram": [
                {"Manufacturer": "Colorful", "PartNumber": "P1", "Capacity": 17179869184,
                 "Speed": 4800, "ConfiguredClockSpeed": 6000, "SMBIOSMemoryType": 34},
                {"Manufacturer": "Colorful", "PartNumber": "P1", "Capacity": 17179869184,
                 "Speed": 4800, "ConfiguredClockSpeed": 6000, "SMBIOSMemoryType": 34},
            ],
            "gpu": [
                {"Name": "Microsoft Basic Display Adapter", "AdapterRAM": 0},
                {"Name": "AMD Radeon(TM) Graphics", "AdapterRAM": 536870912},
                {"Name": "NVIDIA GeForce RTX 5080", "AdapterRAM": 4293918720},
            ],
        }
        info = sysinfo.parse_cim(sample)
        self.assertEqual(info["ram"]["total_gb"], 32)
        self.assertEqual(len(info["ram"]["modules"]), 2)
        self.assertEqual(info["gpu"]["name"], "NVIDIA GeForce RTX 5080")


if __name__ == "__main__":
    unittest.main()
