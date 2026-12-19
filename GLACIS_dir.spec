# -*- mode: python ; coding: utf-8 -*-
# GLACIS - cau hinh dong goi DUY NHAT.
#  - build_installer.bat: dang THU MUC (dist\GLACIS\) cho bo cai Inno Setup - mo nhanh, it bi antivirus bao nham.
#  - build_exe.bat (GLACIS.spec dat ONEFILE = True roi chay file nay): 1 file dist\GLACIS.exe chay khong can cai.
import os

ONEFILE = globals().get("ONEFILE", False)

# So phien ban: file VERSION -> sinh build/version_info.gen.txt tu mau version_info.txt
VER = open("VERSION", encoding="utf-8-sig").read().strip()
_v = ([int(x) for x in VER.split(".") if x.isdigit()] + [0, 0, 0, 0])[:4]
os.makedirs("build", exist_ok=True)
VERSION_FILE = os.path.join("build", "version_info.gen.txt")
with open("version_info.txt", encoding="utf-8") as _f:
    _txt = _f.read().replace("$TUPLE", str(tuple(_v))).replace("$VER4", ".".join(map(str, _v))).replace("$VER", VER)
with open(VERSION_FILE, "w", encoding="utf-8") as _f:
    _f.write(_txt)

LHM_SKIP_FILES = {
    "LibreHardwareMonitor.exe", "LibreHardwareMonitor.exe.config", "LibreHardwareMonitor.config",
    "Aga.Controls.dll", "OxyPlot.dll", "OxyPlot.WindowsForms.dll", "Microsoft.Win32.TaskScheduler.dll",
}
lhm_datas = []
for name in sorted(os.listdir("lhm")):
    full = os.path.join("lhm", name)
    if not os.path.isfile(full) or name in LHM_SKIP_FILES or name.endswith((".pdb", ".xml")):
        continue
    lhm_datas.append((full, "lhm"))

# assets: bo ban sao/anh khong dung de exe va bo cai nhe hon
ASSET_SKIP = {os.path.join("assets", "original_rgb"), os.path.join("assets", "vga_lcd", "pet.gif"),
              os.path.join("assets", "board_glacial.png")}
asset_datas = []
for root, _dirs, files in os.walk("assets"):
    if any(root == s or root.startswith(s + os.sep) for s in ASSET_SKIP):
        continue
    for name in files:
        full = os.path.join(root, name)
        if full not in ASSET_SKIP:
            asset_datas.append((full, root))

# Man TURZX 5.2": font (Be Vietnam Pro, Chakra Petch) + nen/video cho cac mau ROG.
# turzx_screen.py tim chung o <_MEIPASS>/turzx/... nen giu nguyen duong dan tuong doi.
turzx_datas = []
for sub in ("fonts", "assets"):
    for root, _dirs, files in os.walk(os.path.join("turzx", sub)):
        for name in files:
            turzx_datas.append((os.path.join(root, name), root))

a = Analysis(
    ['glacis.py'],
    pathex=[],
    binaries=[],
    datas=asset_datas + turzx_datas + [('web', 'web'), ('tools/PresentMon.exe', 'tools'), ('VERSION', '.')] + lhm_datas,
    hiddenimports=['webview.platforms.winforms', 'webview.platforms.edgechromium', 'clr',
                   'pystray._win32', 'fps_pm'],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=['tkinter', '_tkinter'],   # v2.3.2: da bo giao dien Tk cu
    noarchive=False,
    optimize=0,
)
pyz = PYZ(a.pure)

_exe_args = dict(
    name='GLACIS',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,                 # UPX hay bi antivirus bao nham + giai nen cham
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    uac_admin=True,
    icon=['assets/app_icon.ico'],
    version=VERSION_FILE,
)

if ONEFILE:
    exe = EXE(pyz, a.scripts, a.binaries, a.datas, [], runtime_tmpdir=None, upx_exclude=[], **_exe_args)
else:
    exe = EXE(pyz, a.scripts, [], exclude_binaries=True, **_exe_args)
    coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, upx_exclude=[], name='GLACIS')
