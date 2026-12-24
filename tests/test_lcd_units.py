"""Don vi hien thi cua man 5 inch: trong app phai dung chuan (49°C, 53 W)."""
import unittest

import rog_lcd as RL


class TestLcdUnits(unittest.TestCase):
    def test_nhiet_do_moi_kieu_viet(self):
        for u in ("°C", "Â°C", "C", "c", "deg C", "degC", "℃"):
            self.assertEqual(RL.norm_unit(u), "°C", u)

    def test_don_vi_khac_giu_nguyen(self):
        for u in ("W", "%", "MHz", "RPM", "V", "mbar", "L/h"):
            self.assertEqual(RL.norm_unit(u), u)

    def test_doan_don_vi_khi_nguon_khong_co(self):
        self.assertEqual(RL.norm_unit("", "[HWiNFO] CPU (Tctl/Tdie)"), "°C")
        self.assertEqual(RL.norm_unit(None, "CPU Package Power"), "W")

    def test_khoang_cach_truoc_don_vi(self):
        self.assertEqual(RL.format_value(49.2, "°C", None), "49°C")
        self.assertEqual(RL.format_value(3, "%", None), "3%")
        self.assertEqual(RL.format_value(53, "W", None), "53 W")
        self.assertEqual(RL.format_value(1200, "RPM", None), "1200 RPM")
        self.assertEqual(RL.format_value(144, "", None), "144")

    def test_man_that_dung_ky_tu_do_c_gop(self):
        self.assertEqual(RL.panel_value("49°C"), b"49\xe2\x84\x83")
        self.assertEqual(RL.panel_value("40.2 °C"), b"40.2\xe2\x84\x83")
        self.assertEqual(RL.panel_value("49℃"), b"49\xe2\x84\x83")
        self.assertEqual(RL.panel_value("120 °F"), b"120 F")
        self.assertEqual(RL.panel_value("53 W"), b"53 W")
        self.assertEqual(RL.panel_value("3%"), b"3%")
        self.assertEqual(RL.panel_value("--"), b"--")
        self.assertEqual(RL.panel_value(None), b"")

    def test_khong_cat_giua_ky_tu(self):
        self.assertEqual(RL.panel_value("9" * 40 + "°C"), b"9" * 40 + b"\xe2\x84\x83")
        self.assertEqual(RL.panel_value("9" * 41 + "°C"), b"9" * 41)

    def test_goi_tin_gui_len_man(self):
        sent = []
        d = RL.LcdDevice()
        d._send = sent.append
        d.update_telemetry(0, "Nhiệt độ CPU", "49°C")
        p = bytes(sent[0])
        self.assertEqual(p[3:21].rstrip(b"\0"), b"Nhiet do CPU")
        self.assertEqual(p[21:64].rstrip(b"\0"), b"49\xe2\x84\x83")


if __name__ == "__main__":
    unittest.main()
