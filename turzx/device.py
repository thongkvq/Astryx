"""Lái màn TURZX 5.2" (USB 1CBE:0050) — bản dùng lại được của `turzx_probe.py`.

Giao thức: lệnh 500 byte -> DES-CBC (key = IV = b"slv3tuzx", zero-pad 504) -> gói
512 byte có 2 byte đuôi 0xA1 0x1A. Lệnh PNG: header 4 byte (độ dài big-endian)
nằm trong buffer lệnh, ảnh PNG nối ngay sau gói 512 byte trong cùng một lần ghi.

Màn nhận ảnh dọc 720x1280; dashboard vẽ 1280x720 rồi `show_landscape()` xoay 270.
Firmware chỉ giải đúng PNG RGBA (colour type 6); PNG RGB bị lem/vỡ hình.

Chế độ stream: màn tự phát H.264 (lệnh 121 chia chunk, 122 hỏi hàng đợi) còn dashboard
là lớp PNG RGBA gửi bằng lệnh 102, firmware chồng lên video và tôn trọng alpha.
"""

from __future__ import annotations

import io
import struct
import sys
import time
import types

from Crypto.Cipher import DES
from PIL import Image

VID, PID = 0x1CBE, 0x0050

PANEL_W, PANEL_H = 720, 1280  # kích thước ảnh màn thật sự nhận (dọc)

KEY = b"slv3tuzx"

CMD_SYNC = 10
CMD_BRIGHTNESS = 14
CMD_BRIGHTNESS_MAX = 102  # firmware chia thang sáng 0..102 cho mức 0..100
CMD_JPEG = 101
CMD_PNG = 102

# --- chế độ stream: màn tự phát H.264, PNG RGBA (cmd 102) phủ lên trên ---------
# Thứ tự setup đã đo trên màn thật (2026-12-13), mỗi lệnh phải trả byte1 = 0xC8.
CMD_STREAM_STOP = 123  # dừng stream (dọn stream còn dở của bản chạy trước bị kill)
CMD_STREAM_INIT = (111, 112, 13)
CMD_STREAM_AFTER_BRIGHTNESS = 41
CMD_STREAM_FPS = 15  # args = [fps]
CMD_STREAM_CHUNK_SIZE = 17  # reply byte 8..11 = uint32 big-endian
CMD_STREAM_CHUNK = 121  # args = uint32 BE độ dài, [12] = 1 nếu là chunk cuối, rồi chunk
CMD_STREAM_FLOW = 122  # reply byte 8 = số chunk còn trong hàng đợi

DEFAULT_CHUNK_SIZE = 202752  # firmware trả 0 -> dùng mức này (đo trên màn thật)
MIN_CHUNK_SIZE, MAX_CHUNK_SIZE = 1, 1024 * 1024
STREAM_FPS = 25
STREAM_TIMEOUT_MS = 15000  # ghi 1 chunk có thể phải chờ màn tiêu bớt buffer
FLOW_HIGH_WATER = 3  # hàng đợi > 3 thì ngừng gửi, chờ màn tiêu
FLOW_POLL_SECONDS = 0.05

REPLY_SIZE = 512
REPLY_OK = 0xC8  # reply[1] == 0xC8 nghĩa là màn nhận lệnh thành công
TIMEOUT_MS = 2000
DRAIN_READS = 5  # số lần đọc dọn (100 ms/lần) sau mỗi lệnh ở đường cũ

# Đường stream bỏ phần đọc dọn: mỗi lần đọc dọn không có dữ liệu tốn trọn 100 ms
# timeout, mà mỗi chunk đã gửi 121 + 122 nên sẽ chậm thêm ~200 ms/chunk (~120 ms).
# Màn thật không cần dọn ở 121/122; đổi thành True nếu firmware lại cần.
STREAM_DRAIN = False

MAX_PAYLOAD = 1024 * 1024  # gói PNG/JPEG phải < 1 MiB
JPEG_QUALITIES = (90, 85, 80, 70, 60, 50)


class DeviceError(Exception):
    """Lỗi chung khi nói chuyện với màn."""


class DeviceNotFound(DeviceError):
    """Không thấy thiết bị 1CBE:0050 (chưa cắm / khác cổng / màn chưa lên)."""


class DeviceBusy(DeviceError):
    """Thiết bị đang bị tiến trình khác giữ (TURZX.exe, hoặc bản thứ hai)."""


class DeviceLost(DeviceError):
    """Đang gửi thì USB lỗi — vòng lặp chính nên đóng rồi mở lại."""


def ms_since_midnight(now: float | None = None) -> int:
    """Số mili-giây kể từ 00:00 giờ máy tại thời điểm `now` (epoch giây)."""
    now = time.time() if now is None else float(now)
    lt = time.localtime(now)
    midnight = time.mktime((lt.tm_year, lt.tm_mon, lt.tm_mday, 0, 0, 0, 0, 0, -1))
    return int((now - midnight) * 1000)


def packet(cmd: int, payload: bytes = b"", timestamp_ms: int | None = None) -> bytes:
    """Đóng gói một lệnh 500 byte thành gói 512 byte đã mã hoá.

    `timestamp_ms` để test bơm mốc thời gian cố định; bỏ trống thì lấy giờ máy.
    """
    if len(payload) > 492:
        raise ValueError(f"payload của lệnh tối đa 492 byte, nhận {len(payload)}")
    body = bytearray(500)
    body[0] = cmd & 0xFF
    body[2], body[3] = 0x1A, 0x6D
    stamp = ms_since_midnight() if timestamp_ms is None else int(timestamp_ms)
    body[4:8] = struct.pack("<I", stamp & 0xFFFFFFFF)
    body[8:8 + len(payload)] = payload
    enc = DES.new(KEY, DES.MODE_CBC, KEY).encrypt(bytes(body).ljust(504, b"\0"))
    out = bytearray(REPLY_SIZE)
    out[:504] = enc
    out[510], out[511] = 0xA1, 0x1A
    return bytes(out)


def _quality_chain(quality: int) -> list[int]:
    """Chất lượng JPEG thử lần lượt: `quality` rồi hạ dần để vừa 1 MiB."""
    start = max(1, min(100, int(quality)))
    chain = [start]
    chain.extend(q for q in JPEG_QUALITIES if q < start)
    if chain[-1] > 40:  # sàn: thấp hơn 40 thì ảnh đã quá xấu, thà gửi luôn
        chain.append(40)
    return chain


def encode_jpeg(img: Image.Image, quality: int = 90, max_payload: int = MAX_PAYLOAD) -> tuple[int, bytes, bytes]:
    """Mã hoá ảnh thành JPEG (lệnh 101, RGB) ở chất lượng `quality`, hạ dần nếu quá lớn."""
    rgb = img.convert("RGB")
    blob = b""
    for level in _quality_chain(quality):
        buf = io.BytesIO()
        rgb.save(buf, "JPEG", quality=level)
        blob = buf.getvalue()
        if len(blob) <= max_payload:
            break
    return CMD_JPEG, struct.pack(">I", len(blob)), blob


def encode_frame(img: Image.Image, max_payload: int = MAX_PAYLOAD) -> tuple[int, bytes, bytes]:
    """Mã hoá ảnh (đúng kích thước màn nhận) thành `(cmd, header, blob)`.

    Ưu tiên PNG RGBA; nếu vượt `max_payload` thì lùi về JPEG (lệnh 101, RGB)
    với chất lượng giảm dần từ 90. Header luôn là uint32 big-endian = len(blob).
    """
    buf = io.BytesIO()
    # Bắt buộc RGBA: firmware chỉ giải đúng PNG colour type 6.
    img.convert("RGBA").save(buf, "PNG")
    png = buf.getvalue()
    if len(png) <= max_payload:
        return CMD_PNG, struct.pack(">I", len(png)), png
    return encode_jpeg(img, JPEG_QUALITIES[0], max_payload)


def _usb_modules() -> types.SimpleNamespace:
    import usb.core
    import usb.util

    return types.SimpleNamespace(core=usb.core, util=usb.util)


def _is_busy_error(exc: BaseException) -> bool:
    errno = getattr(exc, "errno", None)
    text = str(exc).lower()
    return errno in (13, 16) or "access denied" in text or "insufficient permissions" in text


def _decode_firmware(reply: bytes) -> str:
    """Chuỗi firmware nằm ở byte 8 của reply sync, kết thúc bằng NUL."""
    return reply[8:64].split(b"\0")[0].decode("ascii", "replace").strip()


class Screen:
    """Một kết nối tới màn. Dùng: `s = Screen(); s.open(); s.show_landscape(img)`."""

    def __init__(self, clock=None, usb_module=None, backend=None):
        self._clock = clock or time.time
        self._usb = usb_module
        self._backend = backend
        self.dev = None
        self.ep_out = None
        self.ep_in = None
        self.firmware = ""
        self.streaming = False  # đang phát H.264? close() sẽ gửi 123
        self.chunk_size = DEFAULT_CHUNK_SIZE  # màn trả lời lệnh 17

    @property
    def usb(self):
        if self._usb is None:
            self._usb = _usb_modules()
        return self._usb

    # -- vòng đời ---------------------------------------------------------
    def open(self) -> str:
        """Tìm màn, cấu hình, đồng bộ; trả về chuỗi firmware (vd `turzx_0001_0015`)."""
        usb = self.usb
        backend = self._backend
        if backend is None and sys.platform == "win32":
            import libusb_package  # chỉ có trên Windows

            backend = libusb_package.get_libusb1_backend()

        kwargs = {"idVendor": VID, "idProduct": PID}
        if backend is not None:
            kwargs["backend"] = backend
        try:
            dev = usb.core.find(**kwargs)
        except usb.core.USBError as exc:
            if _is_busy_error(exc):
                raise DeviceBusy(f"không mở được màn 1CBE:0050: {exc}") from exc
            raise DeviceError(f"lỗi tìm thiết bị: {exc}") from exc
        if dev is None:
            raise DeviceNotFound("không thấy màn 1CBE:0050 (chưa cắm, hoặc TURZX.exe đang giữ)")

        try:
            dev.set_configuration()
        except usb.core.USBError as exc:
            # Đã cấu hình sẵn thì set_configuration báo lỗi — vẫn dùng tiếp được,
            # trừ khi lỗi là "bị tiến trình khác giữ".
            if _is_busy_error(exc):
                raise DeviceBusy(f"màn đang bị giữ: {exc}") from exc

        try:
            cfg = dev.get_active_configuration()
            intf = cfg[(0, 0)]
        except (usb.core.USBError, KeyError, IndexError) as exc:
            raise DeviceNotFound(f"không lấy được interface 0 của màn: {exc}") from exc

        ep_out = ep_in = None
        for ep in intf:
            direction = usb.util.endpoint_direction(ep.bEndpointAddress)
            if direction == usb.util.ENDPOINT_OUT and ep_out is None:
                ep_out = ep
            elif direction == usb.util.ENDPOINT_IN and ep_in is None:
                ep_in = ep
        if ep_out is None or ep_in is None:
            raise DeviceNotFound("interface 0 của màn thiếu endpoint bulk OUT/IN")

        self.dev, self.ep_out, self.ep_in = dev, ep_out, ep_in
        # Bản trước bị tắt ngang giữa lúc gửi khung thì màn còn giữ phản hồi chưa ai đọc:
        # xả hết rồi sync lại tới khi phản hồi đúng là của lệnh sync (byte 0 == 10).
        reply = b""
        for _ in range(3):
            self._drain()
            reply = self._send(packet(CMD_SYNC, timestamp_ms=self._now_ms()))
            if reply[:1] == bytes([CMD_SYNC]):
                break
        if len(reply) < 2 or reply[1] != REPLY_OK:
            self.close()
            raise DeviceLost(f"sync không được xác nhận: {reply[:4].hex(' ')}")
        self.firmware = _decode_firmware(reply)
        return self.firmware

    def close(self) -> None:
        """Nhả thiết bị; gọi được nhiều lần. Đang stream thì gửi 123 trước (lỗi bỏ qua)."""
        if self.streaming and self.ep_out is not None:
            self.stop_stream()  # stop_stream đã tự nuốt lỗi
        self.streaming = False
        dev, self.dev, self.ep_out, self.ep_in = self.dev, None, None, None
        if dev is None:
            return
        try:
            self.usb.util.dispose_resources(dev)
        except Exception:  # noqa: BLE001 — đóng thì không nên ném lỗi
            pass

    # -- lệnh -------------------------------------------------------------
    def brightness(self, level: int) -> bytes:
        """Đặt độ sáng 0..100 (ngoài dải thì kẹp lại)."""
        level = max(0, min(100, int(level)))
        arg = int(level / 100 * CMD_BRIGHTNESS_MAX)
        return self._send(packet(CMD_BRIGHTNESS, bytes([arg]), timestamp_ms=self._now_ms()))

    def show_landscape(self, img: Image.Image, fmt: str = "jpeg", quality: int = 90) -> bytes:
        """Gửi dashboard ngang 1280x720: xoay 270 -> JPEG (lệnh 101) hoặc PNG (lệnh 102).

        `fmt="jpeg"` cho animation (nhanh ~121 ms, đủ ~6 fps); `fmt="png"` giữ đường
        PNG RGBA cũ (chậm ~215 ms) và tự lùi về JPEG khi ảnh quá 1 MiB.
        """
        if img.size != (PANEL_H, PANEL_W):
            raise ValueError(f"ảnh phải là {PANEL_H}x{PANEL_W} (ngang), nhận {img.size}")
        portrait = img.transpose(Image.Transpose.ROTATE_270)
        mode = (fmt or "jpeg").strip().lower()
        if mode == "jpeg":
            cmd, header, blob = encode_jpeg(portrait, quality)
        elif mode == "png":
            cmd, header, blob = encode_frame(portrait)
        else:
            raise ValueError(f'fmt phải là "jpeg" hoặc "png", nhận {fmt!r}')
        return self._send(packet(cmd, header, timestamp_ms=self._now_ms()) + blob)

    # -- chế độ stream (màn tự phát H.264) --------------------------------
    def start_stream(self, fps: int = STREAM_FPS, brightness: int | None = None) -> int:
        """Dọn stream cũ rồi vào chế độ stream; trả về kích thước chunk (byte).

        Thứ tự đã đo trên màn thật: 123, 111, 112, 13, brightness, 41, xoá lớp
        PNG (ảnh RGBA trong suốt qua 102), 15 [fps], 17 (hỏi chunk size). Mỗi
        lệnh đều phải được màn xác nhận 0xC8, sai thì ném `DeviceLost`.
        """
        self.streaming = False
        self._stream_cmd(CMD_STREAM_STOP)  # dọn stream còn dở từ bản chạy trước
        for cmd in CMD_STREAM_INIT:
            self._stream_cmd(cmd)
        if brightness is not None:
            self.brightness(int(brightness))
        self._stream_cmd(CMD_STREAM_AFTER_BRIGHTNESS)
        # Xoá lớp PNG cũ: gửi ảnh trong suốt hoàn toàn qua đúng đường PNG ngang.
        transparent = Image.new("RGBA", (PANEL_H, PANEL_W), (0, 0, 0, 0))
        self.show_landscape(transparent, fmt="png")
        self._stream_cmd(CMD_STREAM_FPS, bytes([max(1, min(255, int(fps)))]))

        reply = self._stream_cmd(CMD_STREAM_CHUNK_SIZE)
        size = struct.unpack(">I", reply[8:12])[0] if len(reply) >= 12 else 0
        if not (MIN_CHUNK_SIZE <= size <= MAX_CHUNK_SIZE):
            size = DEFAULT_CHUNK_SIZE  # firmware trả 0 (hoặc rác) -> mức đã đo
        self.chunk_size = size
        self.streaming = True
        return size

    def feed(self, chunk: bytes, last: bool = False) -> int:
        """Gửi một chunk video (lệnh 121) rồi hỏi hàng đợi (122); trả độ sâu hàng đợi."""
        blob = bytes(chunk)
        if len(blob) > MAX_CHUNK_SIZE:
            raise ValueError(f"chunk tối đa {MAX_CHUNK_SIZE} byte, nhận {len(blob)}")
        args = struct.pack(">I", len(blob)) + (b"\x01" if last else b"\x00")
        pkt = packet(CMD_STREAM_CHUNK, args, timestamp_ms=self._now_ms())
        self._send(
            pkt + blob, drain=STREAM_DRAIN, timeout=STREAM_TIMEOUT_MS, expect=CMD_STREAM_CHUNK
        )
        return self.stream_status()

    def stream_status(self) -> int:
        """Số chunk video còn trong hàng đợi của màn (lệnh 122, reply byte 8)."""
        reply = self._send(
            packet(CMD_STREAM_FLOW, timestamp_ms=self._now_ms()),
            drain=STREAM_DRAIN,
            expect=CMD_STREAM_FLOW,
        )
        return int(reply[8]) if len(reply) > 8 else 0

    def clear_overlay(self) -> None:
        """Dung stream (123) va xoa lop PNG 102 con lai, truoc khi chuyen sang che do frames."""
        self.streaming = False
        self._stream_cmd(CMD_STREAM_STOP)
        transparent = Image.new("RGBA", (PANEL_H, PANEL_W), (0, 0, 0, 0))
        self.show_landscape(transparent, fmt="png")

    def stop_stream(self) -> None:
        """Gửi 123 để màn dừng phát; lỗi (mất màn) bỏ qua vì đây là lúc dọn dẹp."""
        self.streaming = False
        if self.ep_out is None:
            return
        try:
            self._send(packet(CMD_STREAM_STOP, timestamp_ms=self._now_ms()))
        except Exception:  # noqa: BLE001 — dừng stream không bao giờ được ném
            pass

    # -- nội bộ -----------------------------------------------------------
    def _stream_cmd(self, cmd: int, args: bytes = b"") -> bytes:
        """Lệnh setup của stream: giữ đọc dọn như đường cũ, đòi byte1 = 0xC8."""
        reply = self._send(packet(cmd, args, timestamp_ms=self._now_ms()))
        if len(reply) < 2 or reply[1] != REPLY_OK:
            raise DeviceLost(f"lệnh {cmd} không được xác nhận: {reply[:4].hex(' ')}")
        return reply

    def _now_ms(self) -> int:
        return ms_since_midnight(self._clock())

    def _drain(self) -> None:
        """Đọc bỏ mọi phản hồi còn sót trong endpoint IN (tối đa 8 gói, 100 ms mỗi lần)."""
        for _ in range(8):
            try:
                self.ep_in.read(REPLY_SIZE, 100)
            except Exception:  # noqa: BLE001 — timeout nghĩa là đã sạch
                return

    def _send(
        self, data: bytes, drain: bool = True, timeout: int = TIMEOUT_MS, expect: int | None = None
    ) -> bytes:
        """Ghi một gói (lệnh + payload) và đọc phản hồi 512 byte.

        `drain=True` giữ hành vi cũ: đọc dọn 5 gói thừa 100 ms/lần (mất ~100 ms mỗi
        lệnh vì lần đọc đầu timeout). Đường stream truyền `drain=False` cho 121/122
        để poll hàng đợi không tốn 100 ms mỗi lần (xem `STREAM_DRAIN`).
        """
        if self.ep_out is None or self.ep_in is None:
            raise DeviceLost("chưa open() màn")
        usb = self.usb
        try:
            self.ep_out.write(data, timeout)
            reply = bytes(self.ep_in.read(REPLY_SIZE, TIMEOUT_MS))
            # Không đọc dọn thì endpoint IN có thể còn phản hồi cũ (đo thật 2026-12-13:
            # 122 trả về sau 0 ms = phản hồi sót) -> đọc tiếp tới khi byte 0 khớp lệnh.
            for _ in range(DRAIN_READS * 2):
                if expect is None or reply[:1] == bytes([expect]):
                    break
                reply = bytes(self.ep_in.read(REPLY_SIZE, TIMEOUT_MS))
            if drain:
                for _ in range(DRAIN_READS):  # xả byte thừa firmware còn sót
                    try:
                        self.ep_in.read(REPLY_SIZE, 100)
                    except usb.core.USBError:
                        break
            return reply
        except usb.core.USBError as exc:
            raise DeviceLost(f"lỗi USB khi gửi lệnh: {exc}") from exc

