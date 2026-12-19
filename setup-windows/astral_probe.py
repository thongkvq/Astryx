"""Do chip LED ENE tren ASUS ROG Astral RTX 5080 - CHI DOC (buoc 0-6 trong .delegate/astral-led.md).

Khong ghi mau, mode, apply hay flash. Tu buoc 3 chi ghi con tro thanh ghi [0x00, hi, lo]
(giong OpenRGB khi quet), va chi khi buoc 2 da xac nhan chu ky ENE 0xA0..0xAF.
Ket qua: in ra man hinh + astral_probe.json canh file nay.
"""
import ctypes, json, os, sys, time

TARGET_DEV, TARGET_SUB = 0x2C0210DE, 0x89DF1043
ADDR = 0x67
ID_INIT, ID_ENUM, ID_NAME, ID_PCI = 0x0150E828, 0xE5AC921F, 0xCEEE8E9F, 0x2DDFB66E
ID_WRITE, ID_READ = 0x283AC65A, 0x4D7B0709


class NV_I2C_INFO_V3(ctypes.Structure):
    _fields_ = [("version", ctypes.c_uint32), ("display_mask", ctypes.c_uint32),
                ("is_ddc_port", ctypes.c_uint8), ("i2c_dev_address", ctypes.c_uint8),
                ("i2c_reg_address", ctypes.c_void_p), ("reg_addr_size", ctypes.c_uint32),
                ("data", ctypes.c_void_p), ("size", ctypes.c_uint32),
                ("i2c_speed", ctypes.c_uint32), ("i2c_speed_khz", ctypes.c_uint32),
                ("port_id", ctypes.c_uint8), ("is_port_id_set", ctypes.c_uint32)]


assert ctypes.sizeof(NV_I2C_INFO_V3) == 64, ctypes.sizeof(NV_I2C_INFO_V3)

dll = ctypes.CDLL("nvapi64.dll")
qi = dll.nvapi_QueryInterface
qi.restype, qi.argtypes = ctypes.c_void_p, [ctypes.c_uint32]


def fn(fid, *argtypes):
    return ctypes.CFUNCTYPE(ctypes.c_int, *argtypes)(qi(fid))


u32p = ctypes.POINTER(ctypes.c_uint32)
nv_init = fn(ID_INIT)
nv_enum = fn(ID_ENUM, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_int))
nv_name = fn(ID_NAME, ctypes.c_void_p, ctypes.c_char_p)
nv_pci = fn(ID_PCI, ctypes.c_void_p, u32p, u32p, u32p, u32p)
io = (ctypes.c_void_p, ctypes.POINTER(NV_I2C_INFO_V3), u32p)
nv_write, nv_read = fn(ID_WRITE, *io), fn(ID_READ, *io)


def xfer(gpu, write, reg, data_or_n):
    """1 giao dich SMBus nhu i2c_smbus_nvapi.cpp. reg=None -> reg_addr_size=0."""
    i = NV_I2C_INFO_V3()
    i.version = (3 << 16) | ctypes.sizeof(NV_I2C_INFO_V3)
    i.i2c_dev_address = (ADDR << 1) & 0xFF
    regb = ctypes.c_uint8(reg or 0)
    i.i2c_reg_address = ctypes.cast(ctypes.byref(regb), ctypes.c_void_p) if reg is not None else None
    i.reg_addr_size = 0 if reg is None else 1
    n = len(data_or_n) if write else data_or_n
    buf = ctypes.create_string_buffer(bytes(data_or_n) if write else b"\0" * n, n)
    i.data, i.size = ctypes.cast(buf, ctypes.c_void_p), n
    i.i2c_speed, i.i2c_speed_khz, i.port_id, i.is_port_id_set = 0xFFFF, 0, 1, 1
    unk = ctypes.c_uint32(0)
    st = (nv_write if write else nv_read)(gpu, ctypes.byref(i), ctypes.byref(unk))
    return st, (None if write else buf.raw)


def ene_read(gpu, reg):
    st, _ = xfer(gpu, True, 0x00, [(reg >> 8) & 0xFF, reg & 0xFF])   # con tro thanh ghi
    if st != 0:
        raise RuntimeError(f"ghi con tro 0x{reg:04X} loi {st}")
    st, d = xfer(gpu, False, 0x81, 1)
    if st != 0:
        raise RuntimeError(f"doc 0x{reg:04X} loi {st}")
    return d[0]


def stop(msg, out):
    print("DUNG:", msg)
    out["stopped"] = msg
    save(out)
    sys.exit(1)


def save(out):
    p = os.path.join(os.path.dirname(os.path.abspath(__file__)), "astral_probe.json")
    with open(p, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
    print("Ghi", p)


out = {"time": time.strftime("%Y-%m-%d %H:%M:%S")}
if nv_init() != 0:
    stop("NvAPI_Initialize loi", out)

# Buoc 0: PCI
arr, cnt = (ctypes.c_void_p * 64)(), ctypes.c_int(0)
nv_enum(arr, ctypes.byref(cnt))
gpu = None
for k in range(cnt.value):
    d, s, r, e = (ctypes.c_uint32() for _ in range(4))
    nv_pci(arr[k], ctypes.byref(d), ctypes.byref(s), ctypes.byref(r), ctypes.byref(e))
    nm = ctypes.create_string_buffer(64); nv_name(arr[k], nm)
    print(f"[0] GPU {k}: {nm.value.decode()} dev={d.value:08X} sub={s.value:08X}")
    if d.value == TARGET_DEV and s.value == TARGET_SUB:
        gpu, out["gpu"] = arr[k], {"name": nm.value.decode(), "dev": f"{d.value:08X}", "sub": f"{s.value:08X}"}
if gpu is None:
    stop("khong co card Astral 5080 (2C0210DE/89DF1043)", out)

# Buoc 1: co thiet bi o 0x67 khong (chi doc)
st, d = xfer(gpu, False, None, 1)
if st != 0:
    st, d = xfer(gpu, False, 0x00, 1)
print(f"[1] doc 0x67: status {st} data {d.hex() if d else None}")
out["step1"] = {"status": st}
if st != 0:
    stop("0x67 khong tra loi", out)

# Buoc 2: chu ky ENE 0xA0..0xAF = 0..15 (chi doc)
sig = []
for reg in range(0xA0, 0xB0):
    st, d = xfer(gpu, False, reg, 1)
    sig.append(d[0] if st == 0 else -1)
print("[2] chu ky A0..AF:", sig)
out["signature"] = sig
if sig != list(range(16)):
    stop("chu ky khong phai ENE", out)

# Buoc 3-4: Micron check + ten firmware
micron = bytes(ene_read(gpu, 0x1030 + i) for i in range(16))
name = bytes(ene_read(gpu, 0x1000 + i) for i in range(16))
fw = name[:15].split(b"\0")[0].decode("ascii", "replace")
print(f"[3] 0x1030: {micron!r}")
print(f"[4] firmware: {fw!r}  raw {name.hex()}")
out["micron_raw"], out["firmware"], out["firmware_raw"] = micron.hex(), fw, name.hex()
if micron.startswith(b"Micron"):
    stop("thiet bi Micron", out)
if not fw.startswith("AUMA0-E6K5-"):
    stop(f"firmware la {fw!r}, khong phai AUMA0-E6K5-*", out)

# Buoc 5: config table
cfg = [ene_read(gpu, 0x1C00 + i) for i in range(64)]
n = cfg[0x03]
print("[5] config table:", bytes(cfg).hex())
print(f"    led_count={n}  zone LED 0x03..0x0A={cfg[0x03:0x0B]}  kenh 0x1B..0x22={[hex(x) for x in cfg[0x1B:0x23]]}")
out["config_table"], out["led_count"] = bytes(cfg).hex(), n
out["zones"] = cfg[0x03:0x0B]
out["channels"] = [f"{x:02X}" for x in cfg[0x1B:0x23]]

# Buoc 6: trang thai hien tai
st6 = {k: ene_read(gpu, r) for k, r in (("direct", 0x8020), ("mode", 0x8021), ("speed", 0x8022), ("direction", 0x8023))}
cnt_ok = 1 <= n <= 32
eff = [ene_read(gpu, 0x8160 + i) for i in range(3 * n)] if cnt_ok else []
dirc = [ene_read(gpu, 0x8100 + i) for i in range(3 * n)] if cnt_ok else []
print(f"[6] trang thai: {st6}")
print(f"    mau effect (R,B,G): {bytes(eff).hex()}")
print(f"    mau direct (R,B,G): {bytes(dirc).hex()}")
out["state"] = st6
out["effect_rbg"], out["direct_rbg"] = bytes(eff).hex(), bytes(dirc).hex()
if not cnt_ok:
    stop(f"led_count={n} ngoai 1..32", out)
out["ok"] = True
save(out)
print("XONG: buoc 0-6 deu qua.")
