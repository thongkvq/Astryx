"""Test driver USB TURZX (chuyển từ turzx-screen-src/tests/test_device.py sang unittest).

Trên Linux worker không cài pycryptodome, nên nếu thiếu Crypto thì dùng shim DES-CBC
qua openssl (chỉ để test giải/mã gói tin); trên Windows dùng pycryptodome thật.
Không cần màn thật.
"""

from __future__ import annotations

import io
import os
import struct
import sys
import types
import subprocess
import unittest
from contextlib import contextmanager

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)


def _install_des_shim():
    try:
        from Crypto.Cipher import DES as _real  # noqa: F401
        return _real
    except ImportError:
        pass

    class _Cipher:
        def __init__(self, key, iv):
            self.key = bytes(key)
            self.iv = bytes(iv)

        def _run(self, data, decrypt):
            cmd = [
                "openssl", "enc", "-des-cbc",
                "-K", self.key.hex(), "-iv", self.iv.hex(), "-nopad",
                "-provider", "legacy", "-provider", "default",
            ]
            if decrypt:
                cmd.append("-d")
            return subprocess.run(cmd, input=bytes(data), capture_output=True, check=True).stdout

        def encrypt(self, data):
            return self._run(data, False)

        def decrypt(self, data):
            return self._run(data, True)

    class _DES:
        MODE_CBC = 2

        @staticmethod
        def new(key, mode, iv):
            assert mode == 2
            return _Cipher(key, iv)

    crypto = types.ModuleType("Crypto")
    cipher = types.ModuleType("Crypto.Cipher")
    des = types.ModuleType("Crypto.Cipher.DES")
    des.DES = _DES
    des.MODE_CBC = 2
    des.new = _DES.new
    cipher.DES = des
    crypto.Cipher = cipher
    sys.modules.setdefault("Crypto", crypto)
    sys.modules.setdefault("Crypto.Cipher", cipher)
    sys.modules["Crypto.Cipher.DES"] = des
    return des


DES = _install_des_shim()

from turzx import device  # noqa: E402


@contextmanager
def raises(exc):
    try:
        yield
    except exc:
        return
    raise AssertionError(f"không ném {exc.__name__}")


KEY = b"slv3tuzx"
STAMP = 1_766_000_000.0  # mốc thời gian cố định cho test


def decrypt(pkt: bytes) -> bytes:
    return DES.new(KEY, DES.MODE_CBC, KEY).decrypt(pkt[:504])


# --- đóng gói lệnh -------------------------------------------------------
def test_packet_layout_is_deterministic():
    pkt = device.packet(device.CMD_SYNC, timestamp_ms=1234)
    assert len(pkt) == 512
    assert pkt[510:] == b"\xa1\x1a"
    assert pkt == device.packet(device.CMD_SYNC, timestamp_ms=1234)
    assert pkt != device.packet(device.CMD_SYNC, timestamp_ms=1235)

    body = decrypt(pkt)
    assert len(body) == 504
    assert body[0] == device.CMD_SYNC
    assert body[1] == 0
    assert (body[2], body[3]) == (0x1A, 0x6D)
    assert struct.unpack("<I", body[4:8])[0] == 1234
    assert body[8:] == b"\0" * 496


def test_packet_carries_payload_after_header():
    pkt = device.packet(device.CMD_BRIGHTNESS, b"\x3d", timestamp_ms=777)
    body = decrypt(pkt)
    assert body[8] == 0x3D
    assert body[9] == 0
    assert struct.unpack("<I", body[4:8])[0] == 777


def test_packet_rejects_oversized_payload():
    with raises(ValueError):
        device.packet(device.CMD_PNG, b"x" * 493)


def test_ms_since_midnight_in_one_day():
    assert 0 <= device.ms_since_midnight(STAMP) < 86_400_000


# --- mã hoá ảnh ----------------------------------------------------------
def test_png_is_rgba_and_header_has_length():
    img = Image.new("RGB", (720, 1280), (10, 20, 30))
    cmd, header, blob = device.encode_frame(img)
    assert cmd == device.CMD_PNG
    assert struct.unpack(">I", header)[0] == len(blob)
    assert blob[:8] == b"\x89PNG\r\n\x1a\n"
    assert blob[24] == 8  # bit depth
    assert blob[25] == 6  # colour type RGBA — bắt buộc với firmware này
    assert struct.unpack(">I", blob[16:20])[0] == 720
    assert struct.unpack(">I", blob[20:24])[0] == 1280


def test_encode_jpeg_header_and_magic():
    cmd, header, blob = device.encode_jpeg(Image.new("RGB", (720, 1280), (5, 6, 7)), quality=90)
    assert cmd == device.CMD_JPEG
    assert struct.unpack(">I", header)[0] == len(blob)
    assert blob[:2] == b"\xff\xd8"


def test_falls_back_to_jpeg_when_png_too_big():
    img = Image.new("RGB", (720, 1280), (255, 0, 0))
    cmd, header, blob = device.encode_frame(img, max_payload=200)
    assert cmd == device.CMD_JPEG
    assert struct.unpack(">I", header)[0] == len(blob)
    assert blob[:3] == b"\xff\xd8\xff"


# --- thiết bị giả --------------------------------------------------------
class FakeUSBError(Exception):
    def __init__(self, message="usb error", errno=None):
        super().__init__(message)
        self.errno = errno


class _Core:
    USBError = FakeUSBError

    def __init__(self):
        self.find_result = None
        self.find_error = None

    def find(self, **kwargs):
        if self.find_error is not None:
            raise self.find_error
        return self.find_result


class _Util:
    ENDPOINT_OUT = 0x00
    ENDPOINT_IN = 0x80

    @staticmethod
    def endpoint_direction(address):
        return address & 0x80

    @staticmethod
    def dispose_resources(dev):
        dev.disposed = True


class FakeUSB:
    def __init__(self, dev=None, find_error=None):
        self.core = _Core()
        self.util = _Util()
        self.core.find_result = dev
        self.core.find_error = find_error


class FakeEndpoint:
    def __init__(self, address, reply=b""):
        self.bEndpointAddress = address
        self.reply = reply
        self.writes = []
        self.served = 0
        self.error = None

    def write(self, data, timeout=None):
        if self.error is not None:
            raise self.error
        self.writes.append(bytes(data))
        return len(data)

    def read(self, size, timeout=None):
        if self.error is not None:
            raise self.error
        if self.served == 0:  # mỗi lệnh ghi xong màn trả đúng một gói
            self.served += 1
            return self.reply
        raise FakeUSBError("hết dữ liệu", errno=110)


class FakeInterface:
    def __init__(self, endpoints):
        self._endpoints = endpoints

    def __iter__(self):
        return iter(self._endpoints)


class FakeConfig:
    def __init__(self, endpoints):
        self._interface = FakeInterface(endpoints)

    def __getitem__(self, key):
        return self._interface


def sync_reply(firmware=b"turzx_0001_0015"):
    reply = bytearray(512)
    reply[0] = device.CMD_SYNC  # màn thật lặp lại mã lệnh ở byte 0: "0a c8 ..."
    reply[1] = device.REPLY_OK
    reply[8:8 + len(firmware)] = firmware
    return bytes(reply)


class FakeDevice:
    def __init__(self, reply=None):
        self.ep_out = FakeEndpoint(0x01)
        self.ep_in = FakeEndpoint(0x81, reply or sync_reply())
        self.configured = False
        self.disposed = False
        original_write = self.ep_out.write

        def write_then_reset(data, timeout=None):
            self.ep_in.served = 0  # lệnh mới -> màn trả gói mới
            return original_write(data, timeout)

        self.ep_out.write = write_then_reset

    def set_configuration(self):
        self.configured = True

    def get_active_configuration(self):
        return FakeConfig([self.ep_out, self.ep_in])


def make_screen(dev=None, find_error=None):
    usb = FakeUSB(dev, find_error)
    return device.Screen(usb_module=usb, clock=lambda: STAMP), usb


# --- open / lỗi thiết bị -------------------------------------------------
def test_open_returns_firmware_and_syncs():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    assert screen.open() == "turzx_0001_0015"
    assert dev.configured is True
    assert len(dev.ep_out.writes) == 1
    assert decrypt(dev.ep_out.writes[0])[0] == device.CMD_SYNC


def test_open_raises_device_not_found():
    screen, _ = make_screen(None)
    with raises(device.DeviceNotFound):
        screen.open()


def test_open_raises_device_busy_when_access_denied():
    screen, _ = make_screen(None, FakeUSBError("Access denied (insufficient permissions)", errno=13))
    with raises(device.DeviceBusy):
        screen.open()


def test_sync_without_ok_raises_device_lost():
    dev = FakeDevice(reply=bytes(512))
    screen, _ = make_screen(dev)
    with raises(device.DeviceLost):
        screen.open()


# --- lệnh -----------------------------------------------------------------
def test_brightness_maps_0_100_to_0_102():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    screen.brightness(60)
    assert decrypt(dev.ep_out.writes[-1])[0] == device.CMD_BRIGHTNESS
    assert decrypt(dev.ep_out.writes[-1])[8] == 61  # int(60/100*102)
    screen.brightness(100)
    assert decrypt(dev.ep_out.writes[-1])[8] == 102
    screen.brightness(250)  # kẹp về 100
    assert decrypt(dev.ep_out.writes[-1])[8] == 102


def test_show_landscape_rotates_to_720x1280_and_sends_png():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    screen.show_landscape(Image.new("RGB", (1280, 720), (10, 20, 30)), fmt="png")

    sent = dev.ep_out.writes[-1]
    body = decrypt(sent)
    assert body[0] == device.CMD_PNG
    length = struct.unpack(">I", body[8:12])[0]
    png = sent[512:512 + length]
    assert len(png) == length
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    assert png[25] == 6  # RGBA gửi lên màn
    assert struct.unpack(">I", png[16:20])[0] == 720
    assert struct.unpack(">I", png[20:24])[0] == 1280


def test_show_landscape_jpeg_is_default_and_uses_cmd_101():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    screen.show_landscape(Image.new("RGB", (1280, 720), (40, 90, 160)))

    sent = dev.ep_out.writes[-1]
    body = decrypt(sent)
    assert body[0] == device.CMD_JPEG  # lệnh 101, không phải 102 PNG
    length = struct.unpack(">I", body[8:12])[0]
    jpeg = sent[512:512 + length]
    assert len(jpeg) == length
    assert jpeg[:2] == b"\xff\xd8"  # SOI — đúng là JPEG
    assert jpeg[-2:] == b"\xff\xd9"  # EOI
    with Image.open(io.BytesIO(jpeg)) as img:
        assert img.size == (720, 1280)  # đã xoay 270 sang dọc
        assert img.mode == "RGB"


def test_show_landscape_jpeg_quality_changes_size():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    img = Image.new("RGB", (1280, 720), (200, 120, 60))
    screen.show_landscape(img, fmt="jpeg", quality=95)
    high = struct.unpack(">I", decrypt(dev.ep_out.writes[-1])[8:12])[0]
    screen.show_landscape(img, fmt="jpeg", quality=30)
    low = struct.unpack(">I", decrypt(dev.ep_out.writes[-1])[8:12])[0]
    assert low < high


def test_show_landscape_rejects_unknown_format():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    with raises(ValueError):
        screen.show_landscape(Image.new("RGB", (1280, 720)), fmt="bmp")


def test_show_landscape_rejects_portrait_image():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    with raises(ValueError):
        screen.show_landscape(Image.new("RGB", (720, 1280)))


def test_usb_error_while_sending_raises_device_lost():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    dev.ep_out.error = FakeUSBError("Pipe error", errno=32)
    with raises(device.DeviceLost):
        screen.show_landscape(Image.new("RGB", (1280, 720)))


def test_close_disposes_and_clears_state():
    dev = FakeDevice()
    screen, _ = make_screen(dev)
    screen.open()
    screen.close()
    assert dev.disposed is True
    assert screen.ep_out is None
    screen.close()  # gọi lại không lỗi


# --- chế độ stream: setup 121/122, chunk, flow control --------------------
class PanelOut:
    def __init__(self, panel):
        self.panel = panel
        self.bEndpointAddress = 0x01
        self.writes = []
        self.timeouts = []
        self.error = None

    def write(self, data, timeout=None):
        if self.error is not None:
            raise self.error
        self.writes.append(bytes(data))
        self.timeouts.append(timeout)
        return len(data)


class PanelIn:
    def __init__(self, panel):
        self.panel = panel
        self.bEndpointAddress = 0x81
        self.reads = []
        self.error = None

    def read(self, size, timeout=None):
        self.reads.append(timeout)
        if self.error is not None:
            raise self.error
        return self.panel.reply()


class FakePanel:
    """Màn giả trả lời theo lệnh: 17 -> chunk size (byte 8..11), 122 -> queue depth (byte 8)."""

    def __init__(self, chunk_size=device.DEFAULT_CHUNK_SIZE, depth=0, reject=()):
        self.chunk_size = chunk_size
        self.depth = depth
        self.reject = set(reject)
        self.ep_out = PanelOut(self)
        self.ep_in = PanelIn(self)
        self.configured = False
        self.disposed = False

    def reply(self):
        if not self.ep_out.writes:
            raise FakeUSBError("chưa có lệnh nào", errno=110)
        cmd = decrypt(self.ep_out.writes[-1][:512])[0]
        out = bytearray(512)
        out[0] = cmd
        out[1] = 0 if cmd in self.reject else device.REPLY_OK
        if cmd == device.CMD_STREAM_CHUNK_SIZE:
            out[8:12] = struct.pack(">I", self.chunk_size)
        elif cmd == device.CMD_STREAM_FLOW:
            out[8] = max(0, min(255, int(self.depth)))
        elif cmd == device.CMD_SYNC:
            out[8:23] = b"turzx_0001_0015"
        return bytes(out)

    def set_configuration(self):
        self.configured = True

    def get_active_configuration(self):
        return FakeConfig([self.ep_out, self.ep_in])


def make_panel_screen(panel):
    screen = device.Screen(usb_module=FakeUSB(panel), clock=lambda: STAMP)
    screen.open()
    return screen


def commands(panel):
    return [decrypt(w)[0] for w in panel.ep_out.writes]


def test_start_stream_setup_order_and_returns_chunk_size():
    panel = FakePanel(chunk_size=150000)
    screen = make_panel_screen(panel)
    panel.ep_out.writes.clear()

    size = screen.start_stream(fps=25, brightness=60)

    assert size == 150000
    assert screen.chunk_size == 150000
    assert screen.streaming is True
    # 123 dọn stream cũ trước, rồi đúng thứ tự đã đo trên màn thật
    assert commands(panel) == [123, 111, 112, 13, 14, 41, 102, 15, 17]
    assert decrypt(panel.ep_out.writes[4])[8] == 61  # int(60/100*102)
    assert decrypt(panel.ep_out.writes[7])[8] == 25  # [fps]
    # bước 4: xoá lớp PNG bằng ảnh trong suốt hoàn toàn, vẫn là PNG RGBA 720x1280
    clear = panel.ep_out.writes[6]
    length = struct.unpack(">I", decrypt(clear)[8:12])[0]
    png = clear[512:512 + length]
    with Image.open(io.BytesIO(png)) as img:
        assert img.mode == "RGBA"
        assert img.size == (720, 1280)
        assert img.getextrema()[3] == (0, 0)


def test_start_stream_accepts_chunk_size_only_in_range():
    for answer, expected in [
        (0, device.DEFAULT_CHUNK_SIZE),  # firmware này trả 0
        (device.MAX_CHUNK_SIZE + 1, device.DEFAULT_CHUNK_SIZE),
        (1, 1),
        (700000, 700000),
    ]:
        panel = FakePanel(chunk_size=answer)
        screen = make_panel_screen(panel)
        assert screen.start_stream() == expected


def test_feed_sends_length_last_flag_and_chunk_bytes():
    panel = FakePanel(depth=2)
    screen = make_panel_screen(panel)
    screen.start_stream()
    panel.ep_out.writes.clear()

    chunk = b"\x00\x00\x00\x01payload"
    depth = screen.feed(chunk, last=False)

    assert depth == 2
    sent, flow = panel.ep_out.writes[0], panel.ep_out.writes[1]
    body = decrypt(sent)
    assert body[0] == device.CMD_STREAM_CHUNK
    assert struct.unpack(">I", body[8:12])[0] == len(chunk)
    assert body[12] == 0
    assert sent[512:] == b"\x00\x00\x00\x01payload"
    assert decrypt(flow)[0] == device.CMD_STREAM_FLOW

    panel.ep_out.writes.clear()
    screen.feed(b"tail", last=True)
    assert decrypt(panel.ep_out.writes[0])[12] == 1  # last chunk của file


def test_stream_commands_skip_drain_reads_but_setup_keeps_them():
    panel = FakePanel(depth=0)
    screen = make_panel_screen(panel)
    screen.start_stream()

    panel.ep_in.reads.clear()
    screen.feed(b"abcd", last=False)
    assert len(panel.ep_in.reads) == 2  # đúng 1 reply cho 121 + 1 cho 122
    assert panel.ep_in.reads == [device.TIMEOUT_MS, device.TIMEOUT_MS]

    panel.ep_in.reads.clear()
    screen.stream_status()
    assert len(panel.ep_in.reads) == 1

    panel.ep_in.reads.clear()
    screen.brightness(50)  # lệnh setup: vẫn đọc dọn như đường cũ
    assert len(panel.ep_in.reads) == 1 + device.DRAIN_READS


def test_stream_status_reports_queue_depth():
    panel = FakePanel(depth=3)
    screen = make_panel_screen(panel)
    screen.start_stream()
    assert screen.stream_status() == 3
    panel.depth = 0
    assert screen.stream_status() == 0


def test_start_stream_raises_device_lost_when_command_rejected():
    panel = FakePanel(reject={111})
    screen = make_panel_screen(panel)
    with raises(device.DeviceLost):
        screen.start_stream()
    assert screen.streaming is False


def test_feed_rejects_chunk_bigger_than_one_mib():
    panel = FakePanel()
    screen = make_panel_screen(panel)
    screen.start_stream()
    with raises(ValueError):
        screen.feed(b"x" * (device.MAX_CHUNK_SIZE + 1))


def test_close_stops_running_stream_with_123():
    panel = FakePanel()
    screen = make_panel_screen(panel)
    screen.start_stream()
    panel.ep_out.writes.clear()

    screen.close()

    assert commands(panel) == [123]
    assert panel.disposed is True
    assert screen.streaming is False
    assert screen.ep_out is None


def test_close_ignores_stop_errors():
    panel = FakePanel()
    screen = make_panel_screen(panel)
    screen.start_stream()
    panel.ep_out.error = FakeUSBError("pipe error", errno=32)
    screen.close()  # không được ném
    assert panel.disposed is True


def test_stop_stream_is_safe_without_open_device():
    screen, _ = make_screen(None)
    screen.stop_stream()  # chưa open() cũng không lỗi



class TestDevice(unittest.TestCase):
    pass


def _make_case(name, fn):
    def _method(self):
        fn()

    _method.__name__ = name
    return _method


for _name, _fn in list(globals().items()):
    if _name.startswith("test_") and callable(_fn):
        setattr(TestDevice, _name, _make_case(_name, _fn))


if __name__ == "__main__":
    unittest.main()
