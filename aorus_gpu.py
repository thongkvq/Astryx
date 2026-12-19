"""
AORUS RTX 5090 MASTER (ICE) - man LCD Edge View + LED RGB Fusion 2 (Blackwell)
qua bus I2C noi bo cua GPU (NVAPI), khong can Gigabyte Control Center.

Giao thuc port tu (MIT):
  - albancreton/aorus-master-linux  (LCD 0x61, RLE, upload)
  - CodeTorchAI/AorusLcd            (NVAPI I2C, E1/E3 dashboard, RGB Blackwell 0x75)
  - OpenRGB GigabyteRGBFusion2BlackwellGPUController

Quy tac an toan (theo AorusLcd):
  - Chi ghi tren port 1, toc do 400 kHz.
  - Truoc khi ghi LCD phai probe EB 03 + doc 8 byte.
  - KHONG BAO GIO doc tu 0x75 (RGB) - doc se treo bus.
  - Chi 1 tien trinh dieu khien bus: tat GCC (AorusLcdService) va OpenRGB truoc.
"""

import ctypes
import struct
import sys
import threading
import time

# ---------------------------------------------------------------- constants --
W, H = 320, 170
DESC = bytes([0x01, 0x00, 0x0B, 0xA9, 0x01, 0x00, 0x40, 0x01, 0xAA, 0x00, 0x01, 0x00])
FB_STATIC, FB_TEXT, FB_GIF = 0x01300000, 0x01320000, 0x00000000
MAGIC = bytes([0xCB, 0x55, 0xAC, 0x38])

OP_SAVE, OP_FW, OP_GETMODE, OP_GETDISP = 0xAA, 0xD6, 0xDE, 0xDF
OP_SETDISP, OP_FEED, OP_SETMODE, OP_SETAREA, OP_OPEN = 0xE1, 0xE3, 0xE5, 0xE6, 0xE7
OP_PROBE, OP_SETLOOP = 0xEB, 0xF3
# Vung mau tren man LCD (tu GvLedLib.dll / GLedId_0x22): ((mode+1)<<4) + (area-100)
# Faith 1/2: 1=logo, 2=STATUS, 3=so; Faith 3: 1/4/5=logo, 2=STATUS, 3=so; Text: 1=chu
PANEL_AREAS = {0: (0x11, 0x12, 0x13), 1: (0x21, 0x22, 0x23),
               2: (0x31, 0x32, 0x33, 0x34, 0x35), 4: (0x51,)}

LCD_ADDR, RGB_ADDR_BW, GPU_PORT = 0x61, 0x75, 1
SPEED_400K = 6

LCD_MODES = ["Faith 1 (thông số)", "Faith 2 (thông số)", "Faith 3 (thông số)",
             "Ảnh tĩnh", "Chữ (text)", "GIF", "Chibi clock", "Carousel"]
DASH_ELEMENTS = ["GPU Temp", "GPU Clock", "GPU Usage", "Fan Speed",
                 "VRAM Clock", "VRAM Usage", "FPS", "TGP (= PWR, công suất W)"]

RGB_MODES = {  # Blackwell
    "Static": 0x01, "Breathing": 0x02, "Flashing": 0x03, "Dual Flashing": 0x04,
    "Color Cycle": 0x05, "Wave": 0x06, "Gradient": 0x07, "Color Shift": 0x08,
    "Tricolor": 0x09, "Dazzle": 0x0A,
}
RGB_MULTI = {0x08, 0x09, 0x0A}
RGB_ZONES = 6
# 3 vung nhu GCC (RTX 5090 MASTER / ICE). Vung -> cac zone phan cung (0..5).
# Da kiem tra tren card that: 0,1 = 2 quat ben, 2 = quat giua, 3 = LED canh, 5 = backplate, 4 = khong co.
RGB_UI_ZONES = [("Quạt trái", [1]), ("Quạt giữa", [2]), ("Quạt phải", [0]), ("LED cạnh", [3]), ("Backplate", [5])]
RGB_COLOR_OFFSET = 11


class GpuError(Exception):
    pass


# ---------------------------------------------------------------- frames ------
def cmd_frame(op, tail=b""):
    b = bytearray(256)
    b[0] = op
    b[1:5] = MAGIC
    b[5:5 + len(tail)] = bytes(tail)
    return bytes(b)


def f2_frame(flag):
    return cmd_frame(0xF2, bytes([flag]))


def make_f1_header(fb, nchunks, nframes, delay, usize, flag=1, mode=None):
    h = bytearray(256)
    h[0] = 0xF1
    h[1:5] = MAGIC
    h[5:9] = fb.to_bytes(4, "big")
    h[9] = flag
    h[10:14] = nchunks.to_bytes(4, "big")
    h[14:16] = nframes.to_bytes(2, "big")
    h[16] = min(255, delay)
    h[17] = mode if mode is not None else (2 if usize >= 20480 else 1)
    return bytes(h)


def build_upload(pdata, fb, flag=1, nframes=0, delay=0, mode=None):
    n = len(pdata) // 256 + 1
    frames = [("begin", f2_frame(1)),
              ("header", make_f1_header(fb, n, nframes, delay, len(pdata), flag, mode))]
    for c in range(n):
        seg = pdata[c * 256:(c + 1) * 256]
        frames.append(("chunk", seg + bytes(256 - len(seg))))
    frames.append(("end", f2_frame(2)))
    return frames


# ---------------------------------------------------------------- pixels ------
def image_to_le565(im):
    """PIL RGB 320x170 -> RGB565 little-endian (thuan Python, khong nap numpy)."""
    im = im.convert("RGB")
    r, g, b = [ch.tobytes() for ch in im.split()]
    out = bytearray(len(r) * 2)
    j = 0
    for rv, gv, bv in zip(r, g, b):
        v = ((rv & 0xF8) << 8) | ((gv & 0xFC) << 3) | (bv >> 3)
        out[j] = v & 0xFF
        out[j + 1] = v >> 8
        j += 2
    return bytes(out)


def fit_image(img, fit="cover", bg=(0, 0, 0)):
    from PIL import Image, ImageOps
    img = ImageOps.exif_transpose(img)
    if img.mode in ("RGBA", "LA", "P"):
        img = img.convert("RGBA")
        base = Image.new("RGB", img.size, bg)
        base.paste(img, mask=img.split()[-1])
        img = base
    else:
        img = img.convert("RGB")
    if fit == "stretch":
        return img.resize((W, H), Image.LANCZOS)
    if fit == "fit":
        out = Image.new("RGB", (W, H), bg)
        t = ImageOps.contain(img, (W, H), Image.LANCZOS)
        out.paste(t, ((W - t.width) // 2, (H - t.height) // 2))
        return out
    return ImageOps.fit(img, (W, H), Image.LANCZOS)


def render_text(text, size=40, fg=(139, 141, 139), bg=(0, 0, 0)):
    """Mau xam #8b8d8b giong GCC: hieu ung cau vong cua man dung xam lam mat na."""
    from PIL import Image, ImageDraw, ImageFont
    im = Image.new("RGB", (W, H), bg)
    d = ImageDraw.Draw(im)
    font = None
    for name in ("segoeuib.ttf", "arialbd.ttf", "DejaVuSans-Bold.ttf", "DejaVuSans.ttf"):
        try:
            font = ImageFont.truetype(name, size)
            break
        except Exception:
            pass
    font = font or ImageFont.load_default()
    bb = d.multiline_textbbox((0, 0), text, font=font, align="center")
    d.multiline_text(((W - (bb[2] - bb[0])) / 2 - bb[0], (H - (bb[3] - bb[1])) / 2 - bb[1]),
                     text, font=font, fill=fg, align="center")
    return im


def rle_encode_frame(px):
    """Byte-identical voi Compress_RLE cua GCC (port tu aorus-master-linux)."""
    mv = memoryview(px).cast("H")
    n = len(mv)
    if n < 3:
        raise ValueError("frame quá nhỏ")
    out = bytearray()
    i = 0
    while i < n:
        wend = i + min(0x7FFF, n - i)
        wlen = wend - i
        if wlen < 4:
            diff, same = wlen, 0
        else:
            j = i
            while True:
                if j + 2 == wend:
                    diff, same = wlen, 0
                    break
                if mv[j] == mv[j + 1] == mv[j + 2]:
                    rs = j
                    j += 2
                    while j < wend - 1 and mv[j] == mv[j + 1]:
                        j += 1
                    diff, same = rs - i, j + 1 - rs
                    break
                j += 1
        if diff:
            out += diff.to_bytes(2, "little")
            out += px[2 * i:2 * (i + diff)]
        if same:
            out += (same | 0x8000).to_bytes(2, "little")
            out += px[2 * (i + diff):2 * (i + diff) + 2]
        i += diff + same
    return bytes(out)


def gif_frame_table(sizes):
    n = len(sizes)
    out = bytearray(n.to_bytes(2, "little"))
    cum = 2 + 10 * n
    for s in sizes:
        cum += s
        out += (cum - 1).to_bytes(4, "little")
        out += W.to_bytes(2, "little") + H.to_bytes(2, "little") + (3).to_bytes(2, "little")
    return bytes(out)


def build_gif_payload(path, fit="cover", max_frames=256, delay=None):
    from PIL import Image
    frames, delays = [], []
    with Image.open(path) as im:
        n = getattr(im, "n_frames", 1)
        step = max(1, -(-n // max_frames))
        for i in range(0, n, step):
            im.seek(i)
            frames.append(image_to_le565(fit_image(im.convert("RGBA"), fit)))
            delays.append(im.info.get("duration", 100) * step)
    rle = [rle_encode_frame(f) for f in frames]
    d = delay if delay else min(255, max(1, round(sum(delays) / len(delays))))
    return gif_frame_table([len(r) for r in rle]) + b"".join(rle), len(frames), d


# ---------------------------------------------------------------- NVAPI -------
class NV_I2C_INFO_V3(ctypes.Structure):
    _fields_ = [
        ("version", ctypes.c_uint32),
        ("displayMask", ctypes.c_uint32),
        ("bIsDDCPort", ctypes.c_uint8),
        ("i2cDevAddress", ctypes.c_uint8),
        ("pbI2cRegAddress", ctypes.c_void_p),
        ("regAddrSize", ctypes.c_uint32),
        ("pbData", ctypes.c_void_p),
        ("cbSize", ctypes.c_uint32),
        ("i2cSpeed", ctypes.c_uint32),
        ("i2cSpeedKhz", ctypes.c_uint32),
        ("portId", ctypes.c_uint8),
        ("bIsPortIdSet", ctypes.c_uint32),
    ]


class NvApi:
    ID_INIT, ID_ENUM, ID_NAME = 0x0150E828, 0xE5AC921F, 0xCEEE8E9F
    ID_WRITE, ID_READ = 0x283AC65A, 0x4D7B0709
    ID_PCI = 0x2DDFB66E  # NvAPI_GPU_GetPCIIdentifiers
    _inst = None

    @classmethod
    def get(cls):
        if cls._inst is None:
            cls._inst = cls()
        return cls._inst

    def __init__(self):
        if sys.platform != "win32":
            raise GpuError("NVAPI chỉ có trên Windows.")
        try:
            dll = ctypes.CDLL("nvapi64.dll")
        except OSError:
            raise GpuError("Không load được nvapi64.dll (driver NVIDIA?).")
        qi = dll.nvapi_QueryInterface
        qi.restype = ctypes.c_void_p
        qi.argtypes = [ctypes.c_uint32]

        def fn(fid, *argtypes):
            p = qi(fid)
            if not p:
                raise GpuError(f"nvapi_QueryInterface(0x{fid:08X}) lỗi")
            return ctypes.CFUNCTYPE(ctypes.c_int, *argtypes)(p)

        if fn(self.ID_INIT)() != 0:
            raise GpuError("NvAPI_Initialize lỗi")
        self._enum = fn(self.ID_ENUM, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_int))
        self._name = fn(self.ID_NAME, ctypes.c_void_p, ctypes.c_char_p)
        io = (ctypes.c_void_p, ctypes.POINTER(NV_I2C_INFO_V3), ctypes.POINTER(ctypes.c_uint32))
        self._write = fn(self.ID_WRITE, *io)
        self._read = fn(self.ID_READ, *io)
        u32p = ctypes.POINTER(ctypes.c_uint32)
        self._pci = fn(self.ID_PCI, ctypes.c_void_p, u32p, u32p, u32p, u32p)

    def pci_ids(self, gpu):
        """(device_id, subsystem_id) dang NVAPI: device_id = DEV<<16 | VEN (vd 0x2B8510DE),
        subsystem_id = SUBSYS_DEV<<16 | SUBSYS_VEN (vd 0x89DF1043). Loi -> (0, 0)."""
        d, s, r, e = (ctypes.c_uint32(0) for _ in range(4))
        if self._pci(gpu, ctypes.byref(d), ctypes.byref(s), ctypes.byref(r), ctypes.byref(e)) != 0:
            return 0, 0
        return d.value, s.value

    def gpus(self):
        arr = (ctypes.c_void_p * 64)()
        cnt = ctypes.c_int(0)
        st = self._enum(arr, ctypes.byref(cnt))
        if st != 0:
            raise GpuError(f"NvAPI_EnumPhysicalGPUs lỗi {st}")
        return [arr[i] for i in range(cnt.value)]

    def name(self, gpu):
        buf = ctypes.create_string_buffer(64)
        return buf.value.decode("ascii", "replace") if self._name(gpu, buf) == 0 else "?"

    def _info(self, addr, buf, size):
        i = NV_I2C_INFO_V3()
        i.version = (3 << 16) | ctypes.sizeof(NV_I2C_INFO_V3)
        i.i2cDevAddress = (addr << 1) & 0xFF
        i.pbData = ctypes.cast(buf, ctypes.c_void_p)
        i.cbSize = size
        i.i2cSpeed = 0xFFFF
        i.i2cSpeedKhz = SPEED_400K
        i.portId = GPU_PORT
        i.bIsPortIdSet = 1
        return i

    def write(self, gpu, addr, data):
        buf = ctypes.create_string_buffer(bytes(data), len(data))
        info = self._info(addr, buf, len(data))
        unk = ctypes.c_uint32(0)
        return self._write(gpu, ctypes.byref(info), ctypes.byref(unk))

    def read(self, gpu, addr, n):
        buf = ctypes.create_string_buffer(n)
        info = self._info(addr, buf, n)
        unk = ctypes.c_uint32(0)
        st = self._read(gpu, ctypes.byref(info), ctypes.byref(unk))
        return st, buf.raw


def _is_target_gpu(dev_id, sub_id):
    """Cong an toan: chi card nao tra ve True moi duoc ghi I2C (0x61 / 0x75).
    dev_id, sub_id lay tu NvApi.pci_ids(): dev_id = DEV<<16 | VEN, sub_id = SUBSYS_DEV<<16 | SUBSYS_VEN.
    Card AORUS RTX 5090 Master ICE: VEN 10DE, DEV 2B85, subsystem vendor 1458 (Gigabyte).
    Card cua may nay (ASUS ROG Astral RTX 5080): dev_id 0x2C0210DE, sub_id 0x89DF1043 -> phai ra False."""
    # TODO(human): tra ve True chi khi dung card AORUS 5090 (xem docstring); moi truong hop khac False.
    return False


class BusLock:
    """Mutex dung chung voi AorusLcd (Global\\AorusLcdBusLock) + lock trong tien trinh."""
    _tlock = threading.RLock()

    def __init__(self, timeout_ms=15000):
        self.timeout = timeout_ms
        self.h = None
        if sys.platform == "win32":
            k = ctypes.windll.kernel32
            k.CreateMutexW.restype = ctypes.c_void_p
            k.CreateMutexW.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_wchar_p]
            k.WaitForSingleObject.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
            k.ReleaseMutex.argtypes = [ctypes.c_void_p]
            self.k = k
            self.h = k.CreateMutexW(None, 0, "Global\\AorusLcdBusLock") or \
                k.CreateMutexW(None, 0, "Local\\AorusLcdBusLock")

    def __enter__(self):
        self._tlock.acquire()
        if self.h:
            r = self.k.WaitForSingleObject(self.h, self.timeout)
            if r not in (0, 0x80):  # WAIT_OBJECT_0 / WAIT_ABANDONED
                self._tlock.release()
                raise GpuError("Bus đang bị tiến trình khác giữ (AorusLcd/GCC?).")
        return self

    def __exit__(self, *a):
        if self.h:
            self.k.ReleaseMutex(self.h)
        self._tlock.release()


# ---------------------------------------------------------------- device ------
class AorusGpu:
    def __init__(self, log=print):
        self.log = log
        self.api = None
        self.gpu = None
        self.name = ""
        self.rgb_ok = False
        self.lock = BusLock()

    # ---- bus primitives
    def _w(self, addr, data, retries=5):
        for a in range(retries):
            st = self.api.write(self.gpu, addr, data)
            if st == 0:
                return
            if st != -1 or a == retries - 1:
                raise GpuError(f"I2C write 0x{addr:02X} lỗi (status {st})")
            time.sleep(0.2)

    def _lcd(self, frame):
        self._w(LCD_ADDR, frame)

    def _query(self, op, tail=b"", n=4, retries=5):
        for a in range(retries):
            try:
                self._w(LCD_ADDR, cmd_frame(op, tail), retries=1)
                st, data = self.api.read(self.gpu, LCD_ADDR, n)
                if st == 0:
                    return data
            except GpuError:
                pass
            time.sleep(0.2)
        raise GpuError(f"Đọc lệnh 0x{op:02X} thất bại")

    # ---- open
    def open(self):
        self.api = NvApi.get()
        with self.lock:
            for g in self.api.gpus():
                dev, sub = self.api.pci_ids(g)
                if not _is_target_gpu(dev, sub):
                    self.log(f"VGA: bỏ qua {self.api.name(g)} (PCI {dev:08X}/{sub:08X}) - không phải AORUS 5090")
                    continue
                if self.api.write(g, LCD_ADDR, cmd_frame(OP_PROBE, b"\x03")) != 0:
                    continue
                st, _ = self.api.read(g, LCD_ADDR, 8)
                if st == 0:
                    self.gpu, self.name = g, self.api.name(g)
                    break
            if not self.gpu:
                raise GpuError("Không thấy card AORUS RTX 5090 (đúng PCI ID) có màn Edge View (0x61).")
            # RGB Blackwell: chi probe bang ghi (KHONG doc)
            q = bytearray(64)
            q[0], q[1] = 0x10, 0x01
            self.rgb_ok = self.api.write(self.gpu, RGB_ADDR_BW, q) == 0
        self.log(f"VGA: {self.name} - LCD OK, LED {'OK (0x75)' if self.rgb_ok else 'không trả lời'}")
        return self.name

    @property
    def is_open(self):
        return self.gpu is not None

    def close(self):
        self.gpu = None

    # ---- LCD
    def status(self):
        """Doc trang thai man (fw, che do, thanh phan dashboard) - dung khi chan doan / do giao thuc."""
        with self.lock:
            fw = self._query(OP_FW)
            md = self._query(OP_GETMODE)
            dp = self._query(OP_GETDISP)
        mode = md[1] - 1
        if mode == 9:
            mode = 7
        elems = [DASH_ELEMENTS[i] for i in range(8) if dp[1] & (1 << i)]
        return {"fw": f"{fw[1] >> 4}.{fw[1] & 0xF}", "mode": mode, "on": md[2] == 1,
                "elements": elems, "interval": dp[2]}

    def power(self, on):
        with self.lock:
            self._lcd(cmd_frame(OP_OPEN, bytes([1 if on else 2])))

    def set_panel_color(self, mode, rgb=(0, 0, 0), style=1, bright=100, speed=3, dir_=1, save=True):
        """Dat mau/hieu ung cho cac vung chu/logo cua che do Faith 1-3 / Text qua 0xE6 (GvVGAN30PanelAreaSet)."""
        areas = PANEL_AREAS.get(mode)
        if not areas:
            return
        r, g, b = [max(0, min(255, int(c))) for c in rgb]
        with self.lock:
            for am in areas:
                tail = bytes([am, style & 0xFF, bright & 0xFF, speed & 0xFF, dir_ & 0xFF,
                              0, 0, 0, 1, r, g, b])
                self._lcd(cmd_frame(OP_SETAREA, tail))
                time.sleep(0.03)
            if save:
                self._lcd(cmd_frame(OP_SAVE))

    def set_mode(self, mode):
        with self.lock:
            self._lcd(cmd_frame(OP_SETMODE, bytes([(9 if mode == 7 else mode) + 1])))
            if mode in (0, 1, 2):
                time.sleep(0.05)
                self.set_panel_color(mode, (0, 0, 0), save=True)

    def save(self):
        with self.lock:
            self._lcd(cmd_frame(OP_SAVE))

    def set_dashboard(self, mask, interval=3):
        tail = bytes([1 if mask & (1 << i) else 0 for i in range(8)] + [interval & 0xFF])
        with self.lock:
            self._lcd(cmd_frame(OP_SETDISP, tail))

    def set_carousel(self, modes, interval=5):
        tail = bytes([interval & 0xFF] + [m + 1 for m in modes if 0 <= m <= 6])
        with self.lock:
            for m in modes:
                if m in (0, 1, 2):
                    self.set_panel_color(m, (0, 0, 0), save=False)
            self._lcd(cmd_frame(OP_SETLOOP, tail))
            self._lcd(cmd_frame(OP_SAVE))

    def feed(self, temp=0, clock=0, usage=0, fan=0, mclock=0, musage=0, fps=0, tgp=0):
        c8 = lambda v: max(0, min(255, int(v)))
        c16 = lambda v: max(0, min(65535, int(v)))
        tail = struct.pack(">BHBHHBHH", c8(temp), c16(clock), c8(usage), c16(fan),
                           c16(mclock), c8(musage), c16(fps), c16(tgp))
        with self.lock:
            self._lcd(cmd_frame(OP_FEED, tail))

    def _upload(self, frames, progress=None, chunk_delay=0.01):
        total = len(frames)
        for k, (kind, fr) in enumerate(frames):
            self._lcd(fr)
            time.sleep(0.5 if kind == "begin" else 1.0 if kind == "header" else chunk_delay)
            if progress and k % 20 == 0:
                progress(k / total)
        if progress:
            progress(1.0)

    def upload_image(self, pil_img, fit="cover", progress=None):
        px = image_to_le565(fit_image(pil_img, fit))
        with self.lock:
            self._upload(build_upload(DESC + px, FB_STATIC), progress)
            self._lcd(cmd_frame(OP_SETMODE, bytes([3 + 1])))

    def upload_text(self, text, size=40, rainbow=True, progress=None):
        im = render_text(text, size) if rainbow else render_text(text, size, fg=(0, 0, 0), bg=(255, 255, 255))
        px = image_to_le565(im)
        with self.lock:
            self._upload(build_upload(DESC + px, FB_TEXT), progress)
            self._lcd(cmd_frame(OP_SETMODE, bytes([4 + 1])))
            if rainbow:
                time.sleep(0.1)
                self._lcd(cmd_frame(OP_SAVE))
            else:
                time.sleep(0.05)
                self.set_panel_color(4, (0, 0, 0), save=True)

    def upload_gif(self, path, fit="cover", max_frames=256, delay=None, progress=None):
        payload, n, d = build_gif_payload(path, fit, max_frames, delay)
        self.log(f"GIF: {n} frame, {len(payload) / 1024:.0f} KB, delay {d} ms")
        with self.lock:
            self._lcd(cmd_frame(OP_SETMODE, bytes([5 + 1])))
            time.sleep(0.2)
            self._upload(build_upload(payload, FB_GIF, flag=2, nframes=n, delay=d, mode=2), progress)

    def recover(self):
        """Theo RECOVERY.md cua AorusLcd: tat/bat man, nap 1 frame moi, ve Faith 1."""
        from PIL import Image
        with self.lock:
            self._lcd(cmd_frame(OP_OPEN, b"\x02"))
            time.sleep(1.0)
            self._lcd(cmd_frame(OP_OPEN, b"\x01"))
            time.sleep(1.0)
            px = image_to_le565(Image.new("RGB", (W, H), (0, 0, 0)))
            self._upload(build_upload(DESC + px, FB_STATIC))
            self._lcd(cmd_frame(OP_SETMODE, bytes([3 + 1])))
            time.sleep(0.5)
            self._lcd(cmd_frame(OP_SETMODE, bytes([0 + 1])))
            time.sleep(0.05)
            self.set_panel_color(0, (0, 0, 0), save=True)

    # ---- RGB (Blackwell 0x75, chi ghi)
    def _rgb_send(self, pkt):
        for a in range(3):
            if self.api.write(self.gpu, RGB_ADDR_BW, pkt) == 0:
                time.sleep(0.02)
                return
            time.sleep(0.02)
        raise GpuError("Ghi LED (0x75) thất bại")

    def _rgb_zone_packet(self, hw_zone, mode, colors, speed, brightness):
        colors = colors or [(0, 0, 0)]
        speed = max(1, min(6, int(speed)))
        brightness = 10 if mode == 0x02 else max(1, min(10, int(brightness)))
        maxc = (64 - RGB_COLOR_OFFSET) // 3
        ncol = min(len(colors), maxc) if mode in RGB_MULTI else 0
        p = bytearray(64)
        p[0] = 0x16 if mode == 0x00 else 0x12
        p[1] = 0x01
        p[2] = mode
        p[3] = speed
        p[4] = brightness
        p[5:8] = bytes(colors[0])
        p[9] = hw_zone
        p[10] = ncol
        for i in range(ncol):
            p[RGB_COLOR_OFFSET + 3 * i:RGB_COLOR_OFFSET + 3 * i + 3] = bytes(colors[i])
        return p

    def _rgb_save(self):
        s = bytearray(64)
        s[0], s[1] = 0x13, 0x01
        self._rgb_send(s)

    def rgb_apply_zones(self, per_zone, save=True):
        """per_zone: {hw_zone: (mode, colors, speed, brightness)} - moi vung 1 hieu ung."""
        if not self.rgb_ok:
            raise GpuError("Bộ điều khiển LED (0x75) không trả lời.")
        with self.lock:
            for zone in range(RGB_ZONES):
                mode, colors, speed, br = per_zone.get(zone, (0x01, [(0, 0, 0)], 3, 1))
                self._rgb_send(self._rgb_zone_packet(zone, mode, colors, speed, br))
            if save:
                self._rgb_save()

    def rgb_identify(self, hw_zone, color=(255, 255, 255)):
        """Chi bat 1 zone phan cung (nhap nhay) de biet zone nao nam o dau. Khong luu."""
        per = {z: (0x01, [(0, 0, 0)], 3, 1) for z in range(RGB_ZONES)}
        per[hw_zone] = (0x03, [color], 5, 10)
        self.rgb_apply_zones(per, save=False)



# ---------------------------------------------------------------- feed loop ---
def _power_w(nv, g):
    """Cong suat hien tai (W). Blackwell (RTX 50): nvmlDeviceGetPowerUsage bi dung yen
    -> doc field NVML_FI_DEV_POWER_INSTANT (186) truoc."""
    try:
        r = nv.nvmlDeviceGetFieldValues(g, [186])[0]
        if r.nvmlReturn == 0:
            return (int(r.value.uiVal) + 999) // 1000
    except Exception:
        pass
    try:
        return (nv.nvmlDeviceGetPowerUsage(g) + 999) // 1000
    except Exception:
        return 0


class GpuFeedRunner:
    """Day thong so GPU (NVML) len dashboard man VGA ~1 Hz."""

    def __init__(self, dev: AorusGpu, log=print, on_sample=None, push=True):
        """push=False: chi doc NVML cho giao dien (khong ghi bus I2C)."""
        self.dev, self.log, self.on_sample, self.push = dev, log, on_sample, push
        self.stop_evt = threading.Event()
        self.thread = None

    @property
    def running(self):
        return self.thread is not None and self.thread.is_alive()

    def start(self):
        self.stop()
        self.stop_evt.clear()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def stop(self):
        self.stop_evt.set()
        if self.thread and self.thread.is_alive():
            self.thread.join(timeout=3)
        self.thread = None

    def _run(self):
        try:
            import pynvml as nv
            nv.nvmlInit()
            g = nv.nvmlDeviceGetHandleByIndex(0)
        except Exception as e:
            self.log(f"NVML lỗi: {e}")
            return
        if self.push:
            self.log("Đang đẩy thông số lên màn VGA (1 Hz)...")
        errs = 0
        while not self.stop_evt.is_set():
            t0 = time.monotonic()
            try:
                temp = nv.nvmlDeviceGetTemperature(g, 0)
                clk = nv.nvmlDeviceGetClockInfo(g, 0)
                use = nv.nvmlDeviceGetUtilizationRates(g).gpu
                mclk = nv.nvmlDeviceGetClockInfo(g, 2)
                mem = nv.nvmlDeviceGetMemoryInfo(g)
                mu = mem.used * 100 / max(1, mem.total)
                pw = _power_w(nv, g)
                fan = 0
                try:
                    fan = nv.nvmlDeviceGetFanSpeedRPM(g, 0).speed
                except Exception:
                    try:
                        fan = nv.nvmlDeviceGetFanSpeed(g)
                    except Exception:
                        pass
                if self.on_sample:
                    self.on_sample(dict(temp=temp, clk=clk, use=use, fan=fan, mclk=mclk, mu=mu, pw=pw))
                if self.push:
                    self.dev.feed(temp, clk, use, fan, mclk, mu, 0, pw)
                errs = 0
            except Exception as e:
                errs += 1
                if errs in (1, 10):
                    self.log(f"Lỗi feed VGA: {e}")
            self.stop_evt.wait(max(0.1, 1.0 - (time.monotonic() - t0)))
