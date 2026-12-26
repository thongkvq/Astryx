#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Kiem tra tinh bo cai ban Rust (chay tren Linux, chi thu vien chuan).

Kiem:
- AppId hai file .iss trung nhau; URL/SHA thanh phan tai trung nhau.
- Moi file/thu muc ma build.ps1 chep co that; danh sach chep du file Rust doc luc chay.
- [InstallDelete] chi trong {app}; khong dung APPDATA/LOCALAPPDATA.
- Cho tien trinh khi cai/go, tach autostart Trial, CRT tinh va kiem tra exe.
- Ngoac {} trong build.ps1 can.
- build.rs (dich gia Windows MSVC) tao .res doc lai duoc: icon, group icon, version info.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RUST = ROOT / "rust"
ISS_PY = ROOT / "Astryx.iss"
ISS_RS = RUST / "installer" / "Astryx-rs.iss"
PS1 = RUST / "installer" / "build.ps1"
BUILD_RS = RUST / "app" / "build.rs"
ICON = ROOT / "assets" / "app_icon.ico"
CARGO_TOML = RUST / "Cargo.toml"

ERRORS = []


def err(msg):
    ERRORS.append(str(msg))


def read_text(path):
    return path.read_text(encoding="utf-8-sig")


def u16(b, at):
    return int.from_bytes(b[at:at + 2], "little")


def u32(b, at):
    return int.from_bytes(b[at:at + 4], "little")


def align4(n):
    return (n + 3) & ~3


# ------------------------------------------------------------------ .iss

def iss_defines(text):
    out = {}
    for m in re.finditer(r'(?m)^\s*#define\s+([A-Za-z_][A-Za-z0-9_]*)\s+"([^"]*)"', text):
        out[m.group(1)] = m.group(2)
    return out


def iss_section(text, name):
    lines = text.splitlines()
    out = []
    inside = False
    for line in lines:
        s = line.strip()
        if s.startswith("[") and s.endswith("]"):
            inside = s[1:-1].lower() == name.lower()
            continue
        if inside:
            out.append(line)
    return out


def installer_variant(text, trial):
    pattern = r"(?ms)^#ifndef TrialInstaller\n(.*?)(?:^#else\n(.*?))?^#endif\n"
    return re.sub(pattern, lambda m: (m.group(2) or "") if trial else m.group(1), text)


def check_trial_autostart(text):
    trial = installer_variant(text, trial=True)
    if re.search(r'''(?im)^[^;\n].*(?:Name:\s*"autostart"|--autostart\s+(?:on|off)|WizardIsTaskSelected\('autostart'\)|:= QueryAutostartTask|I_AUTO\b)''', trial):
        err("Trial hiển thị, truy vấn hoặc chạy tác vụ tự chạy của Full.")
    uninstall = "\n".join(iss_section(trial, "UninstallRun"))
    if not re.search(r'(?m)^Filename: .*Parameters: "--help".*RunOnceId: "AstryxAutostartOff"', uninstall):
        err("Trial phải thay mục gỡ tự chạy cũ trong nhật ký gỡ cài.")
    full = installer_variant(text, trial=False)
    tasks = "\n".join(iss_section(full, "Tasks"))
    uninstall = "\n".join(iss_section(full, "UninstallRun"))
    autostart = re.search(r'(?m)^Name: "autostart"[^\n]*$', tasks)
    if not autostart or "unchecked" in autostart.group():
        err("Full phải giữ mục tự chạy được chọn mặc định.")
    if 'Parameters: "--autostart off"' not in uninstall:
        err("Full phải xoá tác vụ tự chạy khi gỡ cài.")


def check_uninstall_wait(text, prepare):
    quit_body = text.partition("function QuitAndWaitForAstryx: String;")[2].partition("\nend;")[0]
    for call in (
        "WaitProcessGone('{#AppExe}', Old, 30000)",
        "WaitProcessGone('AstryxSensors.exe', ExpandConstant('{app}\\AstryxSensors.exe'), 30000)",
        "if Result <> '' then Log(Result)",
    ):
        if call not in quit_body:
            err("QuitAndWaitForAstryx thiếu %s" % call)
    if not re.search(r"Exec\(Old, '--quit'[^\n]*ewWaitUntilTerminated", quit_body):
        err("Cài đè và gỡ cài phải chờ lệnh --quit của exe cũ trả về.")
    event = text.partition("procedure CurUninstallStepChanged")[2].partition("\nend;")[0]
    if not re.search(r"(?s)if CurUninstallStep <> usUninstall then Exit;\s*ErrorText := QuitAndWaitForAstryx;.*if ErrorText <> '' then begin\s*if UninstallSilent then\s*LogSilentUninstallError\(ErrorText\)\s*else\s*SuppressibleMsgBox\(.*?;\s*Abort;", event):
        err("Gỡ cài phải chờ hai tiến trình trước khi xoá và dừng khi có lỗi, kể cả khi gỡ im lặng.")
    if "Result := QuitAndWaitForAstryx" not in prepare:
        err("PrepareToInstall phải chặn chép đè nếu không thể xác nhận app đã thoát.")


def check_process_detection(text):
    process = text.partition("function ProcessRunning")[2].partition("\nend;")[0]
    wait = text.partition("function WaitProcessGone")[2].partition("\nend;")[0]
    probe = text.partition("function ProbeExeInUse")[2].partition("\nend;")[0]
    if (text.count("CreateOleObject('WbemScripting.SWbemLocator')") != 1
            or "if not WmiTried then begin" not in text or "Result := WmiReady" not in text):
        err("Bộ cài phải dùng lại kết nối WMI.")
    if (not re.search(r"(?s)except\s+WmiReady := False;\s+Result := PROCESS_UNKNOWN", process)
            or not all(state in process for state in ("PROCESS_GONE", "PROCESS_RUNNING"))
            or not re.search(r"if P = '' then\s+Result := PROCESS_UNKNOWN", process)):
        err("ProcessRunning phải phân biệt vắng, đang chạy và không xác định.")
    if ("OpenExeForProbe(FullPath, $40000000, 0, 0, 3," not in probe
            or "ErrorCode := DLLGetLastError" not in probe or "Result := PROCESS_UNKNOWN" not in probe):
        err("Cách dự phòng phải thử mở độc quyền tệp đã có và giữ trạng thái không xác định khi gặp lỗi.")
    if not re.search(r"(?s)State := ProbeExeInUse\(FullPath\);.*if State = PROCESS_UNKNOWN then begin\s*Result := '[^\n]+;\s*Exit;.*if WaitTickCount >= Deadline then begin.*?PumpWaitMessages;\s*Sleep\(100\);", wait):
        err("Vòng chờ phải có hạn, xử lý thông điệp và báo lỗi nếu cách dự phòng không xác định được tiến trình.")


def check_iss():
    if not ISS_PY.is_file() or not ISS_RS.is_file():
        err("thieu Astryx.iss hoac rust/installer/Astryx-rs.iss")
        return
    py_text = read_text(ISS_PY)
    rs_text = read_text(ISS_RS)
    dp = iss_defines(py_text)
    dr = iss_defines(rs_text)

    def appid(text):
        m = re.search(r'(?m)^AppId=(.+?)\s*$', text)
        return m.group(1).strip() if m else None

    if appid(py_text) is None or appid(py_text) != appid(rs_text):
        err("AppId hai file .iss khac nhau hoac thieu: %r != %r" % (appid(py_text), appid(rs_text)))

    for key in ("WV2Url", "WV2Setup", "PawnUrl", "PawnSetup", "PawnSha"):
        if dp.get(key) != dr.get(key):
            err("define %s khac giua Astryx.iss va Astryx-rs.iss: %r != %r" % (key, dp.get(key), dr.get(key)))

    # Ban Rust nhan nguon/version/thu muc ra qua /D, khong doc VERSION luc compile.
    for macro in ("AppVersion", "AppSource", "AppOut"):
        if not re.search(r'(?m)^\s*#ifndef\s+%s\s*$' % macro, rs_text):
            err("Astryx-rs.iss thieu #ifndef %s (/D)" % macro)
    if re.search(r'FileOpen\s*\(|FileRead\s*\(', rs_text):
        err("Astryx-rs.iss van doc file bang FileOpen/FileRead (phai nhan AppVersion qua /D)")
    if "SourcePath" in rs_text:
        err("Astryx-rs.iss con dung SourcePath")
    for m in re.finditer(r'(?m)^(WizardImageFile|WizardImageFileDynamicDark|WizardSmallImageFile|WizardSmallImageFileDynamicDark)=(.+)$', rs_text):
        for item in m.group(2).split(','):
            if not item.strip().startswith("..\\..\\installer_assets\\"):
                err("duong dan installer_assets chua tinh tu vi tri moi: %s" % item.strip())
                break
    if r'SetupIconFile=..\..\assets\app_icon.ico' not in rs_text:
        err("SetupIconFile phai la ..\\..\\assets\\app_icon.ico")
    if r'Source: "{#AppSource}\*"' not in rs_text:
        err("[Files] phai chep tu {#AppSource}")
    if 'OutputDir={#AppOut}' not in rs_text:
        err("OutputDir phai la {#AppOut}")

    # [InstallDelete]: chi {app}, du muc can don, khong dung logs/data.
    del_lines = iss_section(rs_text, "InstallDelete")
    if not del_lines:
        err("Astryx-rs.iss thieu [InstallDelete]")
    names = []
    for line in del_lines:
        s = line.strip()
        if not s or s.startswith(";"):
            continue
        m = re.search(r'Name:\s*"([^"]*)"', s)
        if not m:
            err("dong [InstallDelete] khong co Name: %s" % s)
            continue
        name = m.group(1)
        names.append(name.lower())
        if not (name.lower() == "{app}" or name.lower().startswith("{app}\\")):
            err("[InstallDelete] co duong dan ngoai {app}: %s" % name)
        if "filesandordirs" in s.lower() and not re.search(r"Check:\s*IsAstryxDir\b", s):
            err("[InstallDelete] xoa ca thu muc phai co Check: IsAstryxDir: %s" % name)
        if any(tok in name.lower() for tok in ("appdata", "localappdata", "userprofile")):
            err("[InstallDelete] dung vao du lieu nguoi dung: %s" % name)
    for need in ("{app}\\_internal", "{app}\\web", "{app}\\turzx", "{app}\\lhm", "{app}\\astryx.mode"):
        if need.lower() not in names:
            err("[InstallDelete] thieu %s" % need)
    if any("logs" in n for n in names):
        err("[InstallDelete] khong duoc xoa {app}\\logs")
    if re.search(r'(?im)^\s*\[UninstallDelete\]', rs_text):
        err("Astryx-rs.iss khong duoc co [UninstallDelete]")
    clean = "\n".join(l for l in rs_text.splitlines() if not l.lstrip().startswith(";"))
    if re.search(r'(?i)appdata', clean):
        err("Astryx-rs.iss nhac toi APPDATA/LOCALAPPDATA (khong duoc dung vao du lieu nguoi dung)")

    # Giao dien, tac vu, dong lenh giu nguyen.
    for needle in ("--quit", "--autostart on", "--autostart off", "--tray", "RESTARTAPP", "RestartApp"):
        if needle not in rs_text:
            err("Astryx-rs.iss thieu %s" % needle)
    if re.search(r'(?i)taskkill|terminateprocess|stop-process', rs_text):
        err("Astryx-rs.iss dung cach tat ep (taskkill/TerminateProcess/Stop-Process)")

    # OTA bao toan trang thai tu chay: doc task that bang COM Schedule.Service truoc khi thay exe,
    # chi bat lai khi AUTO_ON (khong tu bat khi AUTO_OFF / AUTO_UNKNOWN), giu thu tu khai bao Pascal.
    for sym in ("IsOtaSilent", "QueryAutostartTask", "OtaAutostartState", "AUTO_ON", "AUTO_OFF", "AUTO_UNKNOWN"):
        if sym not in rs_text:
            err("Astryx-rs.iss thieu %s cho bao toan autostart khi OTA" % sym)
    pos_restart = rs_text.find("function RestartApp")
    pos_ota = rs_text.find("function IsOtaSilent")
    pos_query = rs_text.find("function QueryAutostartTask")
    pos_install = rs_text.find("procedure InstallComponents")
    pos_prepare = rs_text.find("function PrepareToInstall")
    if not (0 <= pos_restart < pos_ota < pos_query < pos_install < pos_prepare):
        err("thu tu khai bao Pascal sai: RestartApp -> IsOtaSilent -> QueryAutostartTask -> InstallComponents -> PrepareToInstall")
    query_body = rs_text[pos_query:pos_install] if 0 <= pos_query < pos_install else ""
    if re.search(r'(?i)schtasks', query_body):
        err("QueryAutostartTask khong duoc dung schtasks (exit code khong phan biet task bi tat)")
    for needle in (
        "CreateOleObject('Schedule.Service')",
        ".Connect",
        ".GetFolder('\\')",
        ".GetTasks(1)",
        ".Count",
        ".Item(",
        "CompareText",
        "'Astryx'",
        ".Enabled",
        "try",
        "except",
    ):
        if needle not in query_body:
            err("QueryAutostartTask thieu %s cho COM Schedule.Service" % needle)
    prepare_body = rs_text[pos_prepare:].partition("\nend;")[0]
    if "OtaAutostartState := QueryAutostartTask" not in prepare_body:
        err("PrepareToInstall phai doc OtaAutostartState := QueryAutostartTask truoc khi thay exe")
    if prepare_body.find("QueryAutostartTask") > prepare_body.find("Result := QuitAndWaitForAstryx"):
        err("PrepareToInstall phai doc trang thai task truoc khi dong/thay exe")
    install_body = rs_text[pos_install:pos_prepare]
    if "if IsOtaSilent then" not in install_body or "if OtaAutostartState = AUTO_ON then" not in install_body:
        err("InstallComponents phai re nhanh IsOtaSilent va chi bat autostart khi OtaAutostartState = AUTO_ON")
    if not any('Parameters: "--tray"' in line and 'Check: RestartApp' in line
               for line in iss_section(rs_text, "Run")):
        err("OTA phải mở lại app bằng --tray khi RestartApp được yêu cầu.")
    check_trial_autostart(rs_text)
    check_uninstall_wait(rs_text, prepare_body)
    check_process_detection(rs_text)


# ------------------------------------------------------------------ build.ps1

def balance_braces(text):
    depth = 0
    i = 0
    line = 1
    n = len(text)
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
            continue
        if c == "#":
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        if c == "'":
            i += 1
            while i < n:
                if text[i] == "'":
                    if i + 1 < n and text[i + 1] == "'":
                        i += 2
                        continue
                    i += 1
                    break
                if text[i] == "\n":
                    line += 1
                i += 1
            continue
        if c == '"':
            i += 1
            while i < n:
                d = text[i]
                if d == "`":
                    i += 2
                    continue
                if d == '"':
                    i += 1
                    break
                if d == "\n":
                    line += 1
                i += 1
            continue
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth < 0:
                return False, line
        i += 1
    return depth == 0, line


def ps1_array(rest, name):
    m = re.search(r'-%s\s+@\(([^)]*)\)' % name, rest)
    if not m:
        return []
    return [x.group(1) for x in re.finditer(r"'([^']*)'", m.group(1))]


def parse_manifest(text):
    items = []
    pat = re.compile(
        r"(?im)^\s*Copy-(File|Tree)\s+-Src\s+'([^']+)'\s+-Dst\s+'([^']+)'(.*)$"
    )
    for m in pat.finditer(text):
        rest = m.group(4)
        items.append({
            "kind": m.group(1).lower(),
            "src": m.group(2).replace("\\", "/").strip("/"),
            "dst": m.group(3).replace("\\", "/").strip("/"),
            "exclude_rel": [x.replace("\\", "/").strip("/") for x in ps1_array(rest, "ExcludeRel")],
            "exclude_names": ps1_array(rest, "ExcludeNames"),
            "exclude_ext": ps1_array(rest, "ExcludeExt"),
        })
    return items


def check_static_crt(ps):
    config = tomllib.loads(read_text(RUST / ".cargo" / "config.toml"))
    targets = config.get("target", {})
    if (targets.get("x86_64-pc-windows-msvc", {}).get("rustflags") != ["-C", "target-feature=+crt-static"]
            or sum("+crt-static" in repr(opts) for opts in targets.values()) != 1
            or "+crt-static" in repr(config.get("build", {}))):
        err("Chỉ đích x86_64-pc-windows-msvc phải bật CRT tĩnh.")
    build = ps.find("& cargo build --release --offline -p astryx")
    guard = re.search(
        r"\[System\.IO\.File\]::ReadAllBytes\(\$builtExe\)\)\s*"
        r"if \(\$exeText -match '[^']*VCRUNTIME140\|MSVCP140[^']*'\) \{\s*throw ", ps,
    )
    if not guard or not 0 <= build < guard.start() < ps.find("Copy-Item -LiteralPath $builtExe"):
        err("build.ps1 phải từ chối Astryx.exe còn import VC++ sau khi build và trước khi đóng gói.")


def check_ps1():
    if not PS1.is_file():
        err("thieu rust/installer/build.ps1")
        return
    raw = PS1.read_bytes()
    if not raw.startswith(b"\xef\xbb\xbf"):
        err("build.ps1 phai la UTF-8 co BOM")
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError as e:
        err("build.ps1 khong phai UTF-8: %s" % e)
        return

    ok, line = balance_braces(text)
    if not ok:
        err("build.ps1 lech ngoac {} (quanh dong %d)" % line)

    for name in ("Version", "TargetDir", "OutDir", "NoInstaller", "Trial"):
        if not re.search(r'\$%s\b' % name, text):
            err("build.ps1 thieu tham so -%s" % name)
    for needle in (
        "cargo build --release --offline -p astryx",
        "CARGO_TARGET_DIR",
        "csc.exe",
        "/platform:x64",
        "/codepage:65001",
        "Unblock-File",
        "AstryxSensors.exe",
        "astryx.mode",
        "Get-FileHash",
        "SHA256",
        "ISCC",
        "VERSION",
    ):
        if needle not in text:
            err("build.ps1 thieu buoc/chuoi: %s" % needle)
    if not re.search(r"if\s*\(\s*-not\s+\$Trial\s*\)\s*\{[^}]*astryx\.mode", text, re.S):
        err("build.ps1 phai chi ghi astryx.mode khi khong co -Trial")
    if not re.search(r"if \(\$Trial\) \{ \$isccArgs \+= '/DTrialInstaller=1' \}.*?& \$iscc @isccArgs", text, re.S):
        err("build.ps1 phải truyền TrialInstaller cho ISCC khi có -Trial.")
    check_static_crt(text)
    if "Remove-OwnedDir" not in text or "IsNullOrWhiteSpace" not in text:
        err("build.ps1 thieu kiem tra duong dan truoc khi xoa thu muc")
    if not re.search(r"WriteAllText\(\(Join-Path \$Stage 'VERSION'\), \$Version", text):
        err("build.ps1 phai ghi VERSION theo -Version vao thu muc Astryx")
    for gen in ("Astryx.exe", "AstryxSensors.exe", "astryx.mode", "VERSION"):
        if gen not in text:
            err("build.ps1 thieu file ra: %s" % gen)

    items = parse_manifest(text)
    if not items:
        err("khong doc duoc danh sach Copy-File/Copy-Tree trong build.ps1")
        return

    sources = set()
    trees = {}
    for item in items:
        src = item["src"]
        dst = item["dst"]
        sources.add(src)
        if item["kind"] == "tree":
            trees[src] = item
        p = ROOT / src
        if item["kind"] == "file":
            if not p.is_file():
                err("build.ps1 chep file khong ton tai: %s" % src)
        else:
            if not p.is_dir():
                err("build.ps1 chep thu muc khong ton tai: %s" % src)
        if dst.startswith("/") or ".." in dst.split("/"):
            err("build.ps1 ghi dich ra ngoai thu muc app: %s" % dst)
    if "turzx" in trees:
        err("build.ps1 chep ca thu muc turzx (se keo theo .py/__pycache__); chi chep turzx\\fonts va turzx\\assets")
    if "tools" in trees:
        err("build.ps1 chep ca thu muc tools (se keo theo .py/__pycache__); chi chep PresentMon.exe")

    for need in ("assets", "web", "turzx/fonts", "turzx/assets", "lhm"):
        if need not in trees:
            err("build.ps1 thieu thu muc chep: %s" % need)
    for need in ("LICENSE", "THIRD_PARTY_NOTICES.md", "tools/PresentMon.exe"):
        if need not in sources:
            err("build.ps1 thieu file chep: %s" % need)

    assets = trees.get("assets", {})
    for need in ("original_rgb", "vga_lcd/pet.gif", "board_glacial.png"):
        if need not in assets.get("exclude_rel", []):
            err("build.ps1 phai loai khoi assets: %s" % need)
    lhm = trees.get("lhm", {})
    lhm_skip = {
        "LibreHardwareMonitor.exe", "LibreHardwareMonitor.exe.config", "LibreHardwareMonitor.config",
        "Aga.Controls.dll", "OxyPlot.dll", "OxyPlot.WindowsForms.dll", "Microsoft.Win32.TaskScheduler.dll",
    }
    missing_lhm = lhm_skip - set(lhm.get("exclude_names", []))
    if missing_lhm:
        err("build.ps1 phai loai khoi lhm: %s" % ", ".join(sorted(missing_lhm)))
    if not {".pdb", ".xml"} <= {e.lower() for e in lhm.get("exclude_ext", [])}:
        err("build.ps1 phai loai .pdb/.xml khoi lhm")
    # Rac phai bi loc.
    for token in ("__pycache__", "'.py'", "'.log'"):
        if token not in text:
            err("build.ps1 thieu bo loc rac: %s" % token)

    def covered(path):
        path = path.replace("\\", "/")
        if path in sources:
            return True
        for src, item in trees.items():
            if path == src or path.startswith(src + "/"):
                rel = path[len(src):].lstrip("/")
                for ex in item["exclude_rel"]:
                    if rel == ex or rel.startswith(ex + "/"):
                        return False
                name = rel.rsplit("/", 1)[-1]
                if name in item["exclude_names"]:
                    return False
                ext = os.path.splitext(name)[1].lower()
                if ext in {e.lower() for e in item["exclude_ext"]}:
                    return False
                if ext in (".py", ".pyc", ".pyo", ".log", ".tmp", ".bak", ".old", ".orig", ".swp"):
                    return False
                return True
        return False

    # Nhung thu ma Rust/C# doc luc chay (grep rust/app, rust/core, rust/render, rust/helper).
    needed = [
        ("VERSION", "backend/system.rs read_version"),
        ("web/index.html", "main.rs resolve_root"),
        ("web/app.js", "web/ (http server)"),
        ("web/styles.css", "web/ (http server)"),
        ("assets/app_icon.ico", "window.rs load_window_icon"),
        ("assets/app_icon_light.ico", "window.rs load_window_icon"),
        ("assets/rig.json", "core/config.rs load_rig"),
        ("assets/board_glacial.json", "core/config.rs load_board_meta"),
        ("assets/gpu/views.json", "render preview views.json"),
        ("assets/fonts", "backend/previews.rs assets/fonts"),
        ("turzx/fonts/ChakraPetch-Bold.ttf", "render/text.rs ChakraPetch-Bold"),
        ("turzx/fonts/ChakraPetch-SemiBold.ttf", "render/text.rs ChakraPetch-SemiBold"),
        ("turzx/fonts/BeVietnamPro-Bold.ttf", "render/text.rs BeVietnamPro-Bold"),
        ("turzx/fonts/BeVietnamPro-SemiBold.ttf", "render/text.rs BeVietnamPro-SemiBold"),
        ("turzx/fonts/BeVietnamPro-Regular.ttf", "render/text.rs BeVietnamPro-Regular"),
        ("turzx/assets/bg_rog.h264", "backend/telemetry.rs"),
        ("lhm/LibreHardwareMonitorLib.dll", "helper AstryxSensors.cs"),
        ("lhm/RAMSPDToolkit-NDD.dll", "helper AstryxSensors.cs"),
        ("tools/PresentMon.exe", "backend/fps.rs + win/fps_monitor.rs"),
        ("LICENSE", "task yeu cau gom"),
        ("THIRD_PARTY_NOTICES.md", "task yeu cau gom"),
    ]
    for path, why in needed:
        p = ROOT / path
        if not p.exists():
            err("file rust can luc chay khong ton tai: %s (%s)" % (path, why))
        if path == "VERSION":
            # build.ps1 ghi VERSION tu -Version (da kiem tra o tren), khong chep tu repo.
            continue
        if not covered(path):
            err("build.ps1 khong chep du file/thu muc: %s (%s)" % (path, why))


# ------------------------------------------------------------------ build.rs / .res

def cargo_version():
    if not CARGO_TOML.is_file():
        return None
    text = read_text(CARGO_TOML)
    m = re.search(r'(?ms)^\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"', text)
    return m.group(1).strip() if m else None


def find_rustc():
    cands = []
    env_rustc = os.environ.get("RUSTC")
    if env_rustc:
        cands.append(Path(env_rustc))
    which = shutil.which("rustc")
    if which:
        cands.append(Path(which))
    cargo_sh = RUST / "cargo.sh"
    if cargo_sh.is_file():
        text = cargo_sh.read_text(encoding="utf-8", errors="replace")
        for m in re.finditer(r'(?m)^\s*D=(.+?)\s*$', text):
            d = m.group(1).strip().strip('"').strip("'")
            cands.append(Path(d) / "cargo" / "bin" / "rustc")
    cands.append(Path.home() / ".cargo" / "bin" / "rustc")
    for p in cands:
        if p.is_file():
            return str(p)
    return None


def parse_res(data):
    entries = []
    at = 0
    while at < len(data):
        if at % 4 != 0:
            raise ValueError("entry lech can 4 byte tai %d" % at)
        if at + 32 > len(data):
            raise ValueError("header cut tai %d" % at)
        size = u32(data, at)
        header = u32(data, at + 4)
        if header != 32:
            raise ValueError("HeaderSize != 32 tai %d: %d" % (at, header))
        if u16(data, at + 8) != 0xFFFF or u16(data, at + 12) != 0xFFFF:
            raise ValueError("resource type/name khong phai so tai %d" % at)
        kind = u16(data, at + 10)
        rid = u16(data, at + 14)
        data_ver = u32(data, at + 16)
        flags = u16(data, at + 20)
        lang = u16(data, at + 22)
        version = u32(data, at + 24)
        chars = u32(data, at + 28)
        body = data[at + 32:at + 32 + size]
        if len(body) != size:
            raise ValueError("du lieu cut tai %d" % at)
        entries.append({
            "kind": kind, "id": rid, "flags": flags, "lang": lang, "data": body,
            "data_ver": data_ver, "version": version, "chars": chars,
        })
        at = align4(at + 32 + size)
    return entries


def parse_ver_block(data, at, end):
    if at + 6 > end:
        raise ValueError("block cut tai %d" % at)
    wlen = u16(data, at)
    vlen = u16(data, at + 2)
    wtype = u16(data, at + 4)
    if wlen < 6 or at + wlen > end:
        raise ValueError("wLength sai tai %d: %d" % (at, wlen))
    block_end = at + wlen
    p = at + 6
    key_chars = []
    while p + 1 < block_end:
        w = u16(data, p)
        p += 2
        if w == 0:
            break
        key_chars.append(chr(w))
    else:
        raise ValueError("khoa khong co null tai %d" % at)
    key = "".join(key_chars)
    p = align4(p)
    vbytes = vlen * 2 if wtype == 1 else vlen
    if p + vbytes > block_end:
        raise ValueError("value cut tai %d" % at)
    value = data[p:p + vbytes]
    p = align4(p + vbytes)
    children = []
    while p + 6 <= block_end:
        cw = u16(data, p)
        if cw == 0:
            break
        child, cend = parse_ver_block(data, p, block_end)
        children.append(child)
        p = align4(cend)
    return {"key": key, "wtype": wtype, "vlen": vlen, "value": value, "children": children}, block_end


def wide_z(value):
    if len(value) % 2 != 0:
        raise ValueError("chuoi UTF-16 le byte")
    s = value.decode("utf-16-le")
    if s.endswith("\x00"):
        s = s[:-1]
    return s


def expected_version_numbers(version):
    core = re.split(r"[-+]", version)[0]
    out = [0, 0, 0, 0]
    for i, part in enumerate(core.split(".")[:4]):
        digits = ""
        for ch in part:
            if ch.isdigit():
                digits += ch
            else:
                break
        out[i] = int(digits) if digits else 0
    return out


def check_res(res_path, version):
    try:
        data = res_path.read_bytes()
        entries = parse_res(data)
    except Exception as e:
        err("khong doc lai duoc .res: %s" % e)
        return
    if not entries:
        err(".res rong")
        return
    first = entries[0]
    if (first["kind"], first["id"], first["flags"], first["lang"], first["data"]) != (0, 0, 0, 0, b""):
        err(".res phai mo dau bang entry rong (32-byte header)")
    rest = entries[1:]
    kinds = {}
    for e in rest:
        kinds.setdefault(e["kind"], []).append(e)
    if 24 in kinds:
        err(".res khong duoc co manifest (RT_MANIFEST)")
    if any(k not in (3, 14, 16) for k in kinds):
        err(".res co loai resource la: %s" % sorted(kinds))
    vers = kinds.get(16, [])
    if len(vers) != 1 or vers[0]["id"] != 1:
        err("RT_VERSION phai co dung 1 ban id 1")
    else:
        v = vers[0]
        if v["flags"] != 0x0030 or v["lang"] != 0x0409:
            err("RT_VERSION flags/lang sai: %#x/%#x" % (v["flags"], v["lang"]))
        try:
            root, root_end = parse_ver_block(v["data"], 0, len(v["data"]))
            if root_end != len(v["data"]):
                err("VS_VERSIONINFO wLength khong bang kich thuoc du lieu")
            if root["key"] != "VS_VERSION_INFO" or root["wtype"] != 0 or root["vlen"] != 52 or len(root["value"]) != 52:
                err("VS_VERSIONINFO key/wType/wValueLength sai")
            fixed = root["value"]
            nums = expected_version_numbers(version)
            ms = (nums[0] << 16) | nums[1]
            ls = (nums[2] << 16) | nums[3]
            got = [u32(fixed, i * 4) for i in range(13)]
            want = [0xFEEF04BD, 0x00010000, ms, ls, ms, ls, 0x3F, 0, 0x40004, 1, 0, 0, 0]
            if got != want:
                err("VS_FIXEDFILEINFO sai: %s != %s" % ([hex(x) for x in got], [hex(x) for x in want]))

            def child(node, key):
                found = [c for c in node["children"] if c["key"] == key]
                return found[0] if len(found) == 1 else None

            sfi = child(root, "StringFileInfo")
            vfi = child(root, "VarFileInfo")
            if sfi is None or vfi is None:
                err("VS_VERSIONINFO thieu StringFileInfo hoac VarFileInfo")
            else:
                tables = [c for c in sfi["children"] if c["key"] == "040904B0"]
                if len(tables) != 1:
                    err("StringFileInfo phai co dung bang 040904B0")
                else:
                    table = tables[0]
                    if table["wtype"] != 1:
                        err("StringTable wType phai 1")
                    strings = {}
                    for c in table["children"]:
                        if c["wtype"] != 1:
                            err("String %s wType phai 1" % c["key"])
                        strings[c["key"]] = wide_z(c["value"])
                    fv = "%d.%d.%d.%d" % tuple(nums)
                    want_strings = {
                        "CompanyName": "Đào Trọng Hiếu",
                        "FileDescription": "Astryx - ROG X870E Glacial hardware control (LCD, LED, fan, pump, water)",
                        "FileVersion": fv,
                        "InternalName": "Astryx",
                        "LegalCopyright": "© 2026 Đào Trọng Hiếu",
                        "OriginalFilename": "Astryx.exe",
                        "ProductName": "Astryx",
                        "ProductVersion": version,
                    }
                    if strings != want_strings:
                        err("StringFileInfo sai: %r != %r" % (strings, want_strings))
                trans = child(vfi, "Translation")
                if trans is None:
                    err("VarFileInfo thieu Translation")
                else:
                    if trans["wtype"] != 0 or trans["vlen"] != 4 or len(trans["value"]) != 4:
                        err("Translation phai 4 byte, wType=0")
                    else:
                        lang, cp = u16(trans["value"], 0), u16(trans["value"], 2)
                        if (lang, cp) != (0x0409, 1200):
                            err("Translation sai: %#x/%#x" % (lang, cp))
        except Exception as e:
            err("phân tich VS_VERSIONINFO loi: %s" % e)

    # Icon: so sanh voi mau trong assets/app_icon.ico.
    ico = ICON.read_bytes()
    count = u16(ico, 4)
    group = bytearray([0, 0, 1, 0]) + count.to_bytes(2, "little")
    want_icons = {}
    for i in range(count):
        d = ico[6 + i * 16:6 + (i + 1) * 16]
        size = u32(d, 8)
        off = u32(d, 12)
        want_icons[i + 1] = ico[off:off + size]
        group += d[:12]
        group += (i + 1).to_bytes(2, "little")
    icons = {e["id"]: e for e in kinds.get(3, [])}
    if set(icons) != set(want_icons):
        err("RT_ICON id sai: %s != %s" % (sorted(icons), sorted(want_icons)))
    else:
        for rid, img in want_icons.items():
            e = icons[rid]
            if e["data"] != img:
                err("RT_ICON %d khac anh trong .ico" % rid)
            if e["flags"] != 0x1030 or e["lang"] != 0x0409:
                err("RT_ICON %d flags/lang sai: %#x/%#x" % (rid, e["flags"], e["lang"]))
    groups = kinds.get(14, [])
    if len(groups) != 1 or groups[0]["id"] != 1:
        err("RT_GROUP_ICON phai co dung 1 ban id 1")
    else:
        g = groups[0]
        if g["data"] != bytes(group):
            err("RT_GROUP_ICON khong khop cac anh .ico")
        if g["flags"] != 0x1030 or g["lang"] != 0x0409:
            err("RT_GROUP_ICON flags/lang sai: %#x/%#x" % (g["flags"], g["lang"]))


def check_build_rs():
    if not BUILD_RS.is_file():
        err("thieu rust/app/build.rs")
        return
    version = cargo_version()
    if not version:
        err("khong doc duoc version tu rust/Cargo.toml")
        return
    rustc = find_rustc()
    if not rustc:
        err("khong tim thay rustc de chay build.rs")
        return
    with tempfile.TemporaryDirectory(prefix="astryx-check-") as tdname:
        td = Path(tdname)
        probe = td / ("build_rs.exe" if os.name == "nt" else "build_rs")
        cp = subprocess.run(
            [rustc, "--edition", "2021", "--crate-type", "bin", "-o", str(probe), str(BUILD_RS)],
            capture_output=True, text=True,
        )
        if cp.returncode != 0:
            err("khong bien dich duoc build.rs: %s" % (cp.stderr or cp.stdout).strip())
            return

        out = td / "out"
        out.mkdir()
        env = os.environ.copy()
        env.update({
            "CARGO_CFG_TARGET_OS": "windows",
            "CARGO_CFG_TARGET_ENV": "msvc",
            "CARGO_PKG_VERSION": version,
            "CARGO_MANIFEST_DIR": str(RUST / "app"),
            "OUT_DIR": str(out),
        })
        rp = subprocess.run([str(probe)], env=env, capture_output=True, text=True)
        if rp.returncode != 0:
            err("build.rs chay loi: %s" % (rp.stderr or rp.stdout).strip())
            return
        lines = [l.strip() for l in rp.stdout.splitlines() if l.strip()]
        link_args = [l.split("=", 1)[1] for l in lines if l.startswith("cargo:rustc-link-arg-bins=")]
        if len(link_args) != 1:
            err("build.rs phai in dung 1 cargo:rustc-link-arg-bins cho Windows MSVC; co %d" % len(link_args))
            return
        res_path = Path(link_args[0])
        if not res_path.is_file():
            err("cargo:rustc-link-arg-bins tro toi file khong ton tai: %s" % res_path)
            return
        try:
            if res_path.resolve().parent != out.resolve():
                err(".res phai nam trong OUT_DIR: %s" % res_path)
        except OSError:
            pass
        rerun = [l.split("=", 1)[1] for l in lines if l.startswith("cargo:rerun-if-changed=")]
        want_rerun = ["build.rs", "Cargo.toml", "../Cargo.toml", "../../assets/app_icon.ico"]
        for need in want_rerun:
            if need not in rerun:
                err("build.rs thieu cargo:rerun-if-changed=%s" % need)
        for rel in rerun:
            p = (RUST / "app") / rel
            if rel.endswith("/") or rel.endswith("\\") or not p.is_file():
                err("cargo:rerun-if-changed phai tro toi dung file: %s" % rel)
        check_res(res_path, version)

        # Dich khac (windows-gnu, linux): khong lam gi, khong ghi .res / khong in link-arg.
        for osname, envname in (("windows", "gnu"), ("linux", "gnu")):
            out2 = td / ("out-" + envname + "-" + osname)
            out2.mkdir()
            env2 = env.copy()
            env2.update({
                "CARGO_CFG_TARGET_OS": osname,
                "CARGO_CFG_TARGET_ENV": envname,
                "OUT_DIR": str(out2),
            })
            rp2 = subprocess.run([str(probe)], env=env2, capture_output=True, text=True)
            if rp2.returncode != 0:
                err("build.rs loi voi dich %s/%s: %s" % (osname, envname, (rp2.stderr or "").strip()))
                continue
            if "rustc-link-arg" in rp2.stdout or any(out2.iterdir()):
                err("build.rs phai khong lam gi voi dich %s/%s" % (osname, envname))


def check_quit_wait():
    app = RUST / "app" / "src"
    main = read_text(app / "main.rs")
    single = read_text(app / "single.rs")
    if not re.search(r"if !single::request_quit\(port, Duration::from_secs\(20\)\) \{[^}]*\bcode = 1;", main):
        err("--quit phải trả mã lỗi nếu chờ thoát thất bại trong 20 giây.")
    if not all(marker in single for marker in (
        "request_quit_until(&mut env, deadline)",
        "OpenProcess(PROCESS_SYNCHRONIZE, 0, pid)",
        "WaitForSingleObject(handle.as_raw_handle(), ms)",
        "let Some(wait) = env.open_process(pid) else {",
        "let _ = send_quit_confirm(env, &mut stream, deadline);",
        "wait(left)",
    )):
        err("--quit trên Windows phải chờ handle tiến trình có quyền đồng bộ.")
    if not re.search(r"probe_pid\(env, &mut stream, probe_deadline\) else \{[^}]*request_legacy_quit\(env, deadline\)", single, re.S):
        err("--quit phải lùi về đường chờ cổng cũ khi không hỏi được PID (bản cũ/quá hạn).")
    if "e.kind() == ErrorKind::ConnectionRefused" in single:
        err("--quit phải coi mọi lỗi kết nối là cổng đã đóng/không có app.")


def main():
    check_iss()
    check_ps1()
    check_quit_wait()
    check_build_rs()
    if ERRORS:
        for e in ERRORS:
            print("LOI: " + e, file=sys.stderr)
        print("That bai: %d loi." % len(ERRORS), file=sys.stderr)
        return 1
    print("OK: AppId/URL/SHA, danh sách chép, InstallDelete, .res, CRT, Trial, chờ thoát khi cài/gỡ và --quit.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
