#!/usr/bin/env python3
"""
Astryx — Sovereign Liquid Glass Hardware Control Studio
ASUS ROG Crosshair X870E Glacial (5" LCD, ARGB LED, Fan/Pump)
& AORUS RTX 5090 MASTER ICE (Edge View LCD, RGB Fusion LED).
"""

import argparse
import ctypes
import os
import sys
import threading

# numpy kem OpenBLAS: mac dinh moi luong CPU (32) commit san 1 buffer 32 MB = ~750 MB.
# App chi dung numpy cho phep tinh anh nho, 1 luong la du. Phai dat TRUOC khi import numpy.
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

HERE =os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)


def _init_win32_dpi():
    if sys.platform != "win32":
        return
    try:
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Astryx.App")
    except Exception:
        pass
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)  # PROCESS_PER_MONITOR_DPI_AWARE
    except Exception:
        try:
            ctypes.windll.user32.SetProcessDPIAware()
        except Exception:
            pass


_CLR_ERR = None


def _safe(fn):
    try:
        return fn()
    except Exception:
        return None


def _init_clr():
    """Nap .NET (pythonnet, netfx) 1 lan o luong chinh TRUOC khi mo bat ky luong nao.
    Truoc day pywebview (luong chinh) va LHM (luong nen) co the cung luc khoi tao pythonnet
    -> loi 'Failed to resolve Python.Runtime.Loader.Initialize' va mat het cam bien CPU/RAM/quat."""
    global _CLR_ERR
    if sys.platform != "win32":
        return
    try:
        import pythonnet
        if pythonnet.get_runtime_info() is None:
            pythonnet.load("netfx")
        import clr  # noqa: F401  (nap san cho pywebview + LHM dung chung)
    except Exception as e:
        _CLR_ERR = str(e)


class _Win32WindowChrome:
    """Applies native HiDPI WM_SETICON (56x56 / 28x28 at 175% DPI) & Win11 rounded corners."""

    def __init__(self, ico_path, ico_path_light=None):
        # v2.3.2: 2 bộ icon — băng (theme tối) / đỏ garnet (theme sáng); đổi theo theme app
        self._paths = {"dark": ico_path, "light": ico_path_light or ico_path}
        self._cache = {}
        self.theme = "dark"
        self.ico_path = ico_path
        self._big = None
        self._small = None

    def set_theme(self, window, theme):
        theme = "light" if theme == "light" else "dark"
        if theme == self.theme and self._big:
            return
        self.theme = theme
        self.ico_path = self._paths.get(theme) or self._paths["dark"]
        self._big, self._small = self._cache.get(theme, (None, None))
        self.apply(window)

    def apply(self, window):
        if sys.platform != "win32" or window is None:
            return
        try:
            native = getattr(window, "native", None)
            if native is None:
                return
            hwnd = int(native.Handle.ToInt64())
            if not hwnd:
                return
        except Exception:
            return

        # 1. Native Windows 11 rounded corners on frameless window
        try:
            dwm = ctypes.windll.dwmapi
            pref = ctypes.c_int(2)  # DWMWCP_ROUND
            dwm.DwmSetWindowAttribute(
                ctypes.c_void_p(hwnd),
                ctypes.c_uint(33),  # DWMWA_WINDOW_CORNER_PREFERENCE
                ctypes.byref(pref),
                ctypes.sizeof(pref),
            )
        except Exception:
            pass

        # 2. Native HiDPI Taskbar + Titlebar icon via LoadImageW + WM_SETICON
        if not self.ico_path or not os.path.exists(self.ico_path):
            return
        try:
            u32 = ctypes.windll.user32
            u32.LoadImageW.argtypes = [
                ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_uint,
                ctypes.c_int, ctypes.c_int, ctypes.c_uint,
            ]
            u32.LoadImageW.restype = ctypes.c_void_p
            u32.SendMessageW.argtypes = [
                ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_void_p,
            ]
            u32.SendMessageW.restype = ctypes.c_size_t

            if not self._big:
                big_sz = max(32, int(u32.GetSystemMetrics(11) or 48))   # SM_CXICON
                sm_sz = max(16, int(u32.GetSystemMetrics(49) or 24))    # SM_CXSMICON
                self._big = u32.LoadImageW(None, self.ico_path, 1, big_sz, big_sz, 0x0010)
                self._small = u32.LoadImageW(None, self.ico_path, 1, sm_sz, sm_sz, 0x0010)

            self._cache[self.theme] = (self._big, self._small)
            if self._big:
                u32.SendMessageW(ctypes.c_void_p(hwnd), 0x0080, 1, self._big)    # ICON_BIG
            if self._small:
                u32.SendMessageW(ctypes.c_void_p(hwnd), 0x0080, 0, self._small)  # ICON_SMALL
                u32.SendMessageW(ctypes.c_void_p(hwnd), 0x0080, 2, self._small)  # ICON_SMALL2
        except Exception:
            pass

    @staticmethod
    def bring_to_front(window):
        if sys.platform != "win32" or window is None:
            return
        try:
            native = getattr(window, "native", None)
            if native is None:
                return
            hwnd = int(native.Handle.ToInt64())
            if hwnd:
                u32 = ctypes.windll.user32
                u32.ShowWindow(ctypes.c_void_p(hwnd), 9)  # SW_RESTORE
                u32.SetForegroundWindow(ctypes.c_void_p(hwnd))
        except Exception:
            pass


def run_app(start_hidden=False, debug=False):
    _init_win32_dpi()
    _init_clr()

    import webview
    import astryx_api as API
    import tray as TRAY

    state = {"window": None, "quitting": False, "tray": None, "single": None, "releasing": False}
    # Thu xuong khay = DONG han cua so -> WebView2 (6 tien trinh, ~300-600 MB) thoat het.
    # Bam mo lai -> show_evt bao vong chinh tao cua so moi (do tren may: mo lai ~1 s).
    show_evt = threading.Event()
    ico_path = TRAY.icon_path("ico")
    chrome = _Win32WindowChrome(ico_path, TRAY.icon_path("ico", "light"))

    ctrl = API.AstryxController()
    if _CLR_ERR:
        ctrl._log(f"Nạp .NET (pythonnet) lỗi: {_CLR_ERR}")
    js_api = API.AstryxJsApi(ctrl)

    def _initial_theme():
        t = ctrl.cfg.get("ui_theme", "system")
        return API.get_system_theme() if t == "system" else t

    chrome.theme = "light" if _initial_theme() == "light" else "dark"
    chrome.ico_path = chrome._paths[chrome.theme]

    def on_theme(eff):
        chrome.set_theme(state["window"], eff)
        try:
            if state["tray"]:
                state["tray"].set_theme(eff)
        except Exception:
            pass

    ctrl.on_theme_cb = on_theme
    server = API.AstryxHttpServer(ctrl)

    def eval_js(script, timeout=3.0):
        """v2.3.4: pywebview evaluate_js chờ kết quả KHÔNG giới hạn thời gian; WebView2 không trả lời
        (vừa bật máy, đang ẩn...) là luồng gọi kẹt mãi. Chạy ở luồng phụ, quá hạn thì bỏ qua."""
        w = state["window"]
        if w is None:
            return
        t = threading.Thread(target=lambda: _safe(lambda: w.evaluate_js(script)), daemon=True, name="EvalJs")
        t.start()
        t.join(timeout)
        if t.is_alive():
            ctrl._log("Giao diện: WebView2 không trả lời lệnh JS (bỏ qua).")

    show_lock = threading.Lock()

    def show_window():
        w = state["window"]
        if state["quitting"]:
            return
        if w is None or state["releasing"]:
            ctrl.set_hidden(False)
            show_evt.set()              # vong chinh se tao cua so moi
            return
        if not show_lock.acquire(blocking=False):
            return                      # đang mở cửa sổ ở luồng khác rồi
        try:
            ctrl.set_hidden(False)
            try:
                w.show()
                w.restore()
            except Exception as e:
                ctrl._log(f"Giao diện: hiện cửa sổ lỗi: {e}")
            chrome.bring_to_front(w)
            chrome.apply(w)
            try:
                ctrl.apply_window_guard()
            except Exception:
                pass
            eval_js("window.__astryxSetHidden && window.__astryxSetHidden(false)")
            _reload_if_stuck()
        finally:
            show_lock.release()

    def _reload_if_stuck():
        """v2.3.4: cửa sổ đã hiện mà trang chưa nạp xong sau 12 s -> nạp lại trang 1 lần."""
        w = state["window"]
        if w is None or state.get("reloaded"):
            return

        def check():
            if state["quitting"] or w.events.loaded.wait(12):
                return
            state["reloaded"] = True
            ctrl._log("Giao diện: trang chưa nạp sau 12 s — nạp lại.")
            _safe(lambda: w.load_url(state["url"])) if state.get("url") else None
        threading.Thread(target=check, daemon=True, name="LoadWatch").start()

    def hide_to_tray():
        w = state["window"]
        if w is None or state["quitting"]:
            return
        try:
            ctrl.remember_window()
        except Exception:
            pass
        if ctrl.cfg.get("tray_release_ui", True):
            # Dong han cua so: webview.start() tra ve, WebView2 thoat; vong chinh cho show_evt.
            ctrl.set_hidden(True)
            state["releasing"] = True
            try:
                w.destroy()
            except Exception as e:
                state["releasing"] = False
                ctrl._log(f"Giao diện: đóng cửa sổ lỗi: {e}")
        else:
            eval_js("window.__astryxSetHidden && window.__astryxSetHidden(true)")
            try:
                w.hide()
            except Exception:
                pass
            ctrl.set_hidden(True)
        if state["tray"]:
            state["tray"].notify_hidden()

    def quit_app():
        if state["quitting"]:
            return
        try:
            ctrl.remember_window()
        except Exception:
            pass
        state["quitting"] = True
        try:
            if state["tray"]:
                state["tray"].stop()
        except Exception:
            pass
        try:
            if state["single"]:
                state["single"].release()
        except Exception:
            pass
        try:
            ctrl.shutdown()
        except Exception:
            pass
        try:
            server.stop()
        except Exception:
            pass
        show_evt.set()                  # danh thuc vong chinh neu dang cho (cua so da dong)
        w = state["window"]
        if w is not None:
            try:
                w.destroy()
            except Exception:
                pass

    # Single instance guard
    single = TRAY.SingleInstance(show_window, quit_app)
    if not single.acquire():
        print("Astryx đang chạy — đã đưa cửa sổ lên.")
        return
    state["single"] = single

    # Wire controller callbacks
    ctrl.on_show_cb = show_window
    ctrl.on_hide_cb = hide_to_tray
    ctrl.on_quit_cb = quit_app

    # Start local HTTP server
    url = server.start()
    state["url"] = url

    # Determine initial background color to prevent white flash during WebView2 init
    eff_theme = ctrl.cfg.get("ui_theme", "system")
    if eff_theme == "system":
        eff_theme = API.get_system_theme()
    # Mau nen luc WebView2 chua ve xong, khop --bg-base cua tung phong cach (styles.css)
    _bg = {"rog": ("#F2F2F4", "#0A0A0D"), "glacial": ("#EEF3F7", "#0C1218"),
           "astral": ("#E9EAEE", "#0D0E11"), "classic": ("#ECEEF2", "#11141C")}
    _pair = _bg.get(ctrl.cfg.get("ui_skin", "rog"), _bg["rog"])
    bg_hex = _pair[0] if eff_theme == "light" else _pair[1]

    # Kéo cửa sổ do Astryx tự làm (native HTCAPTION, win_guard.begin_drag) — tắt cơ chế kéo bằng JS của pywebview
    try:
        webview.settings["DRAG_REGION_SELECTOR"] = ".astryx-pwv-drag-disabled"
    except Exception:
        pass

    def make_window(hidden):
        window = webview.create_window(
            title=f"{API.APP_NAME}",
            url=url,
            js_api=js_api,
            width=1360,
            height=880,
            min_size=(1060, 700),
            resizable=True,
            frameless=True,
            easy_drag=False,
            shadow=True,
            hidden=bool(hidden),
            background_color=bg_hex,
        )
        state["window"] = window
        ctrl.window = window

        def on_closing():
            if state["quitting"] or state["releasing"]:
                return True
            if ctrl.cfg.get("close_to_tray", True):
                threading.Thread(target=hide_to_tray, daemon=True).start()
                return False
            threading.Thread(target=quit_app, daemon=True).start()
            return True

        def on_shown():
            chrome.apply(window)
            try:
                # moi cua so moi deu khoi phuc vi tri/co lan truoc (remember_window luc thu xuong khay)
                ctrl.apply_window_guard(restore_geom=True)
            except Exception:
                pass
            # Re-apply once more after WinForms finishes initial layout
            threading.Timer(0.15, lambda: chrome.apply(window)).start()

        def on_loaded():
            ctrl._log("Giao diện: WebView2 đã nạp trang.")
            chrome.apply(window)
            if hidden and ctrl._hidden:
                eval_js("window.__astryxSetHidden && window.__astryxSetHidden(true)")

        ctrl._log(f"Giao diện: tạo cửa sổ ({'ẩn xuống khay' if hidden else 'hiện'}).")
        window.events.closing += on_closing
        window.events.shown += on_shown
        window.events.loaded += on_loaded
        return window

    # Start System Tray
    try:
        def tray_update_check():
            # Bam "Kiem tra cap nhat" o khay: kiem tra ngay, bao ket qua bang thong bao khay.
            st = ctrl.update_check(True)
            def report():
                import time
                cur = st
                for _ in range(60):
                    if cur.get("state") != "checking":
                        break
                    time.sleep(0.5)
                    cur = ctrl.update_info()
                s_ = cur.get("state")
                if s_ in ("available", "ready"):
                    msg = f"Astryx {cur.get('latest')} đã có. Mở Cài đặt để cập nhật."
                elif s_ == "none":
                    msg = f"Đang dùng bản mới nhất ({cur.get('current')})."
                elif s_ == "error":
                    msg = cur.get("error") or "Kiểm tra cập nhật lỗi."
                else:
                    return
                t = state.get("tray")
                if t:
                    t.notify_msg(msg)
            threading.Thread(target=report, daemon=True, name="TrayUpdateCheck").start()

        tray = TRAY.Tray(
            root=None,
            app_name=API.APP_NAME,
            on_show=show_window,
            on_quit=quit_app,
            temp_toggle=ctrl.vga_toggle_temp_led,
            temp_running=lambda: ctrl.gpu_temp_led.running,
            on_update_check=tray_update_check,
        )
        state["tray"] = tray
        tray.set_theme(chrome.theme)
        ctrl.on_tray_refresh_cb = tray.refresh
        ctrl.on_notify_cb = tray.notify_msg
    except Exception as e:
        ctrl._log(f"Khay hệ thống lỗi: {e}")

    # Start hardware backend (sensors, LCD, LED, Fan, boot auto-restore)
    ctrl.start(start_hidden=bool(start_hidden))

    # Dedicated Edge WebView2 user-data directory in %LOCALAPPDATA%\Astryx\WebView2
    local_app = os.environ.get("LOCALAPPDATA") or os.path.expanduser("~")
    wv_storage = os.path.join(local_app, "Astryx", "WebView2")
    os.makedirs(wv_storage, exist_ok=True)

    release_ui = ctrl.cfg.get("tray_release_ui", True)
    try:
        if start_hidden and release_ui:
            # Bat may (--tray): chua tao WebView2, chi chay phan cung + khay; mo khi nguoi dung bam.
            ctrl._log("Giao diện: chạy dưới khay, chưa nạp WebView2 (tiết kiệm RAM).")
        else:
            make_window(start_hidden)
        while not state["quitting"]:
            if state["window"] is not None:
                webview.start(
                    gui="edgechromium",
                    debug=bool(debug),
                    storage_path=wv_storage,
                    private_mode=False,
                    icon=ico_path,
                )
                state["window"] = None
                ctrl.window = None
                if not state["releasing"]:
                    break               # cua so dong vi ly do khac (thoat app)
                state["releasing"] = False
                ctrl._log("Giao diện: đã đóng WebView2 (chạy dưới khay).")
            show_evt.wait()
            show_evt.clear()
            if state["quitting"]:
                break
            make_window(False)
    finally:
        quit_app()


def _safe_std_streams():
    """v2.3.4: exe khong console co the co stdout ma hoa cp1252 (hoac khong reconfigure duoc) ->
    print chu co dau lam app vang loi 'charmap codec can't encode'. Doi sang UTF-8; khong doi duoc
    thi cho print vao devnull (log that van ghi ra logs/astryx.log)."""
    for name in ("stdout", "stderr"):
        st = getattr(sys, name, None)
        try:
            st.reconfigure(encoding="utf-8", errors="replace")
            continue
        except Exception:
            pass
        try:
            setattr(sys, name, open(os.devnull, "w", encoding="utf-8", errors="replace"))
        except Exception:
            pass


def main():
    _safe_std_streams()

    try:
        with open(os.path.join(getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__))), "VERSION"),
                  encoding="utf-8-sig") as f:
            _ver = f.read().strip()
    except OSError:
        _ver = "?"
    ap = argparse.ArgumentParser(description=f"Astryx v{_ver}")
    ap.add_argument("--tray", action="store_true", help="khởi động ẩn dưới khay hệ thống")
    ap.add_argument("--debug", action="store_true", help="bật DevTools kiểm tra giao diện")
    # Dùng cho bộ cài đặt / gỡ cài đặt
    ap.add_argument("--quit", action="store_true", help="đóng Astryx đang chạy (trả quạt về BIOS) rồi thoát")
    ap.add_argument("--autostart", choices=["on", "off"], help="bật/tắt khởi động cùng Windows")
    # Lệnh chẩn đoán phần cứng (chuyển cho rog_lcd.py)
    ap.add_argument("--list-sensors", action="store_true", help="in toàn bộ cảm biến rồi thoát")
    ap.add_argument("--aura-info", action="store_true", help="in thông tin LED Aura trên main rồi thoát")
    ap.add_argument("--aura-test3", action="store_true", help="chẩn đoán kênh hiệu ứng LED main")
    args = ap.parse_args()

    if args.quit or args.autostart:
        import tray as TRAY
        if args.quit:
            TRAY.request_quit()
        if args.autostart:
            try:
                TRAY.set_autostart(args.autostart == "on")
            except Exception as e:
                print(f"Autostart lỗi: {e}")
                sys.exit(1)
        return

    if args.list_sensors or args.aura_info or args.aura_test3:
        import rog_lcd
        rog_lcd.main()
        return

    run_app(start_hidden=args.tray, debug=args.debug)


if __name__ == "__main__":
    main()
