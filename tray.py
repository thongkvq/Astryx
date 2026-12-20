"""
Chay nen: icon khay he thong (pystray), 1 instance duy nhat, khoi dong cung Windows
(Task Scheduler, quyen cao nhat -> khong hoi UAC moi lan bat may).
"""

import base64
import os
import socket
import subprocess
import sys
import threading

TASK_NAME = "Astryx"
IPC_PORT = 47391
_NOWIN = 0x08000000 if sys.platform == "win32" else 0   # CREATE_NO_WINDOW


# ------------------------------------------------------------ 1 instance --
class SingleInstance:
    """Instance dau mo cong localhost; instance sau gui 'show' roi thoat."""

    def __init__(self, on_show, on_quit=None):
        self.on_show = on_show
        self.on_quit = on_quit
        self.sock = None

    def _bind(self):
        s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            s.bind(("127.0.0.1", IPC_PORT))
        except OSError:
            s.close()
            return None
        s.listen(4)
        return s

    def acquire(self):
        s = self._bind()
        if s is None:
            # v2.3.4: bản cũ phải trả lời "ok" trong 5 s. Không trả lời = bản cũ đã treo
            # -> tự tắt nó rồi chạy bản mới (trước đây bấm mở chỉ im lặng thoát, phải vào Task Manager tắt).
            if _ping_show(timeout=5.0):
                return False
            if not _kill_hung_instance():
                return False
            import time
            for _ in range(20):
                time.sleep(0.25)
                s = self._bind()
                if s is not None:
                    break
            if s is None:
                return False
        self.sock = s
        threading.Thread(target=self._serve, daemon=True, name="SingleInstance").start()
        return True

    def _serve(self):
        sock = self.sock
        while sock is not None:
            try:
                c, _ = sock.accept()
            except OSError:
                return
            try:
                with c:
                    c.settimeout(2)
                    msg = c.recv(16)
                    if msg.startswith(b"show"):
                        try:
                            c.sendall(b"ok")
                        except OSError:
                            pass
                        # v2.3.4: chạy ở luồng riêng — trước đây show_window chạy ngay trên luồng này,
                        # kẹt 1 lần là mọi lần mở sau đều không lên cửa sổ
                        threading.Thread(target=self.on_show, daemon=True, name="IpcShow").start()
                    elif msg.startswith(b"quit") and self.on_quit:
                        threading.Thread(target=self.on_quit, daemon=True).start()
            except OSError:
                continue

    def release(self):
        if self.sock:
            try:
                self.sock.close()
            except OSError:
                pass
            self.sock = None


def _ping_show(timeout=5.0):
    """Gửi 'show' cho bản đang chạy; True nếu nó trả lời (còn sống)."""
    try:
        with socket.create_connection(("127.0.0.1", IPC_PORT), timeout=2) as c:
            c.settimeout(timeout)
            c.sendall(b"show")
            return c.recv(8).startswith(b"ok")
    except OSError:
        return False


def _kill_hung_instance():
    """Tắt tiến trình Astryx cũ đang giữ cổng IPC mà không trả lời. Chỉ tắt đúng chương trình Astryx."""
    try:
        import psutil
    except Exception:
        return False
    me = os.getpid()
    my_name = os.path.basename(sys.executable).lower()
    killed = False
    try:
        conns = psutil.net_connections(kind="tcp")
    except Exception:
        return False
    for cn in conns:
        try:
            if cn.status != psutil.CONN_LISTEN or not cn.laddr or cn.laddr.port != IPC_PORT:
                continue
            if not cn.pid or cn.pid == me:
                continue
            p = psutil.Process(cn.pid)
            name = (p.name() or "").lower()
            if name != my_name and "astryx" not in name:
                continue                      # không phải Astryx -> không đụng vào
            p.kill()
            p.wait(5)
            killed = True
        except Exception:
            continue
    return killed


def request_quit(timeout=20.0):
    """Bao instance dang chay thoat em (tra quat ve BIOS...) va cho no dong han. Dung cho bo cai / go cai."""
    import time
    try:
        with socket.create_connection(("127.0.0.1", IPC_PORT), timeout=2) as c:
            c.sendall(b"quit")
    except OSError:
        return True                      # khong co instance nao dang chay
    end = time.time() + timeout
    while time.time() < end:
        time.sleep(0.4)
        try:
            with socket.create_connection(("127.0.0.1", IPC_PORT), timeout=1):
                pass
        except OSError:
            time.sleep(1.0)              # cho tien trinh giai phong file
            return True
    return False


# -------------------------------------------------------------- autostart --
def launch_command():
    """(chuong trinh, tham so, thu muc lam viec) de chay app an xuong khay."""
    if getattr(sys, "frozen", False):
        exe = os.path.abspath(sys.executable)
        return exe, "--tray", os.path.dirname(exe)
    script = os.path.abspath(sys.argv[0])
    py = sys.executable
    pyw = os.path.join(os.path.dirname(py), "pythonw.exe")
    if os.path.exists(pyw):
        py = pyw
    return py, f'"{script}" --tray', os.path.dirname(script)


def _ps(script):
    enc = base64.b64encode(script.encode("utf-16-le")).decode()
    return subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-EncodedCommand", enc],
                          capture_output=True, text=True, creationflags=_NOWIN, timeout=30)


def _q(s):
    return "'" + s.replace("'", "''") + "'"


def autostart_enabled():
    if sys.platform != "win32":
        return False
    try:
        r = subprocess.run(["schtasks", "/Query", "/TN", TASK_NAME], capture_output=True,
                           creationflags=_NOWIN, timeout=15)
        return r.returncode == 0
    except Exception:
        return False


def set_autostart(on):
    """Tao/xoa task 'RogLcdStudio' chay luc dang nhap, quyen cao nhat, tre 20 s. Can admin."""
    if sys.platform != "win32":
        raise RuntimeError("Chỉ hỗ trợ Windows.")
    if not on:
        r = _ps(f"Unregister-ScheduledTask -TaskName {_q(TASK_NAME)} -Confirm:$false -ErrorAction Stop")
        if r.returncode != 0 and autostart_enabled():
            raise RuntimeError(r.stderr.strip() or "Không xoá được task.")
        return
    exe, args, wd = launch_command()
    script = f"""
$ErrorActionPreference = 'Stop'
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$a = New-ScheduledTaskAction -Execute {_q(exe)} -Argument {_q(args)} -WorkingDirectory {_q(wd)}
$t = New-ScheduledTaskTrigger -AtLogOn -User $user
$t.Delay = 'PT20S'
$p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName {_q(TASK_NAME)} -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Astryx - ROG hardware control' -Force | Out-Null
"""
    r = _ps(script)
    if r.returncode != 0:
        raise RuntimeError((r.stderr or r.stdout).strip() or "Không tạo được task (cần quyền Admin).")


# ------------------------------------------------------------------- tray --
def icon_path(ext="ico", theme="dark"):
    """Tra ve duong dan assets/app_icon[_light].<ext> (tuong thich ca Python thuong va PyInstaller)."""
    base = os.path.join(os.path.dirname(os.path.abspath(__file__)), "assets")
    if theme == "light":
        p = os.path.join(base, f"app_icon_light.{ext}")
        if os.path.exists(p):
            return p
    p = os.path.join(base, f"app_icon.{ext}")
    return p if os.path.exists(p) else None


def make_icon_image(size=64, theme="dark"):
    from PIL import Image, ImageDraw, ImageFont
    for ext in ("ico", "png"):  # v2.3.2: cùng hình với icon taskbar
        p = icon_path(ext, theme)
        if p:
            try:
                with Image.open(p) as src:
                    return src.convert("RGBA").resize((size, size), Image.LANCZOS)
            except Exception:
                pass
    im = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((2, 2, size - 3, size - 3), radius=size // 5, fill=(18, 18, 22, 255),
                        outline=(255, 0, 80, 255), width=max(2, size // 16))
    try:
        f = ImageFont.truetype("segoeuib.ttf", int(size * 0.6))
    except Exception:
        f = ImageFont.load_default()
    d.text((size / 2, size / 2 + 1), "R", font=f, fill=(255, 255, 255, 255), anchor="mm")
    return im


class Tray:
    """Icon khay he thong. Ho tro ca Tkinter (root != None) va WebView2 (root = None)."""

    def __init__(self, root, app_name, on_show, on_quit, temp_toggle=None, temp_running=None,
                 on_update_check=None):
        import pystray
        self.root = root
        self.app_name = app_name

        def call(fn):
            def _h(*_):
                if root is not None:
                    root.after(0, fn)
                else:
                    threading.Thread(target=fn, daemon=True).start()
            return _h

        items = [pystray.MenuItem("Mở Astryx", call(on_show), default=True)]
        if temp_toggle:
            def _tt(*_):
                temp_toggle()
                threading.Timer(1.0, self.refresh).start()
            items.append(pystray.MenuItem("LED VGA theo nhiệt độ", _tt,
                                          checked=lambda _: bool(temp_running and temp_running())))
        if on_update_check:
            items.append(pystray.MenuItem("Kiểm tra cập nhật", call(on_update_check)))
        items += [pystray.Menu.SEPARATOR, pystray.MenuItem("Thoát", call(on_quit))]
        self.icon = pystray.Icon("Astryx", make_icon_image(), app_name, pystray.Menu(*items))
        self._notified = False
        threading.Thread(target=self.icon.run, daemon=True, name="Tray").start()

    def set_theme(self, theme):
        """v2.3.2: doi icon khay theo theme app (bang / do garnet)."""
        try:
            self.icon.icon = make_icon_image(theme=theme)
        except Exception:
            pass

    def notify_msg(self, text):
        """Thong bao chung o khay (vd canh bao SSD nong)."""
        try:
            self.icon.notify(str(text), self.app_name)
        except Exception:
            pass

    def notify_hidden(self):
        if self._notified:
            return
        self._notified = True
        try:
            self.icon.notify("Vẫn chạy nền ở khay hệ thống. Bấm đôi icon để mở lại.", self.app_name)
        except Exception:
            pass

    def refresh(self):
        try:
            self.icon.update_menu()
        except Exception:
            pass

    def stop(self):
        try:
            self.icon.stop()
        except Exception:
            pass
