"""Astryx window guard (v2.3.2).

- Chặn phóng to toàn màn hình (bỏ WS_MAXIMIZEBOX + MaximumSize của Form).
- Giới hạn cỡ cửa sổ tối đa theo "Cỡ giao diện" (100/125/150 %) và DPI màn.
- Lưu / khôi phục vị trí + cỡ cửa sổ (toạ độ vật lý, qua Win32).

Mọi hàm đều nuốt lỗi: hỏng ở đây không được làm hỏng app.
"""
import ctypes
import sys
from ctypes import wintypes

UI_SCALES = (100, 125, 150)
BASE_MAX = (1760, 1100)   # cỡ tối đa (px logic) ở 100 %

_IS_WIN = sys.platform == "win32"

GWL_STYLE = -16
WS_MAXIMIZEBOX = 0x00010000
SWP_NOZORDER = 0x0004
SWP_NOACTIVATE = 0x0010
SWP_FRAMECHANGED = 0x0020
MONITOR_DEFAULTTONULL = 0
MONITOR_DEFAULTTONEAREST = 2


class _MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("rcMonitor", wintypes.RECT),
                ("rcWork", wintypes.RECT), ("dwFlags", wintypes.DWORD)]


def _u32():
    u = ctypes.windll.user32
    u.GetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int]
    u.GetWindowLongW.restype = ctypes.c_long
    u.SetWindowLongW.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_long]
    u.SetWindowLongW.restype = ctypes.c_long
    u.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
    u.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                               ctypes.c_int, ctypes.c_int, ctypes.c_uint]
    u.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
    u.MonitorFromWindow.restype = wintypes.HMONITOR
    u.MonitorFromRect.argtypes = [ctypes.POINTER(wintypes.RECT), wintypes.DWORD]
    u.MonitorFromRect.restype = wintypes.HMONITOR
    u.GetMonitorInfoW.argtypes = [wintypes.HMONITOR, ctypes.POINTER(_MONITORINFO)]
    u.IsZoomed.argtypes = [wintypes.HWND]
    u.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
    return u


def norm_scale(v):
    try:
        v = int(v)
    except Exception:
        return 100
    return v if v in UI_SCALES else 100


def hwnd_of(window):
    if not _IS_WIN or window is None:
        return 0
    try:
        native = getattr(window, "native", None)
        return int(native.Handle.ToInt64()) if native is not None else 0
    except Exception:
        return 0


def _dpi(u, hwnd):
    try:
        return int(u.GetDpiForWindow(wintypes.HWND(hwnd))) or 96
    except Exception:
        return 96


def _work_area(u, hwnd):
    mon = u.MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    mi = _MONITORINFO()
    mi.cbSize = ctypes.sizeof(_MONITORINFO)
    if mon and u.GetMonitorInfoW(mon, ctypes.byref(mi)):
        r = mi.rcWork
        return r.left, r.top, r.right - r.left, r.bottom - r.top
    return None


WM_NCLBUTTONDOWN = 0x00A1
HTCAPTION = 2


def begin_drag(window):
    """Kéo cửa sổ kiểu native (như kéo thanh tiêu đề Windows): ReleaseCapture + WM_NCLBUTTONDOWN/HTCAPTION.
    Chạy trên UI thread của Form. Có luôn Snap trái/phải; phóng to vẫn bị chặn (không có WS_MAXIMIZEBOX)."""
    hwnd = hwnd_of(window)
    if not hwnd:
        return False
    try:
        native = window.native
        from System import Action

        def _do():
            u = ctypes.windll.user32
            pt = wintypes.POINT()
            u.GetCursorPos(ctypes.byref(pt))
            lparam = ((pt.y & 0xFFFF) << 16) | (pt.x & 0xFFFF)
            u.ReleaseCapture()
            u.PostMessageW(wintypes.HWND(hwnd), WM_NCLBUTTONDOWN, HTCAPTION, lparam)

        if getattr(native, "InvokeRequired", False):
            native.BeginInvoke(Action(_do))
        else:
            _do()
        return True
    except Exception:
        return False


def get_rect(window):
    hwnd = hwnd_of(window)
    if not hwnd:
        return None
    try:
        r = wintypes.RECT()
        _u32().GetWindowRect(hwnd, ctypes.byref(r))
        return [r.left, r.top, r.right - r.left, r.bottom - r.top]
    except Exception:
        return None


def _set_form_limits(window, max_w, max_h):
    """MaximumSize + MaximizeBox=False trên Form WinForms (phải chạy ở UI thread)."""
    try:
        native = window.native
        from System import Action  # pythonnet
        from System.Drawing import Size

        def _apply():
            try:
                native.MaximizeBox = False
            except Exception:
                pass
            try:
                mn = native.MinimumSize
                native.MaximumSize = Size(max(int(max_w), int(mn.Width)), max(int(max_h), int(mn.Height)))
            except Exception:
                pass

        if getattr(native, "InvokeRequired", False):
            native.Invoke(Action(_apply))
        else:
            _apply()
    except Exception:
        pass


def lock(window, ui_scale=100, resize_ratio=None, geom=None):
    """Áp khoá phóng to + cỡ tối đa. resize_ratio: đổi cỡ cửa sổ theo tỉ lệ (khi đổi Cỡ giao diện).
    geom: [x, y, w, h] đã lưu để khôi phục (bỏ qua nếu nằm ngoài mọi màn hình)."""
    hwnd = hwnd_of(window)
    if not hwnd:
        return
    try:
        u = _u32()
        st = u.GetWindowLongW(hwnd, GWL_STYLE)
        if st & WS_MAXIMIZEBOX:
            u.SetWindowLongW(hwnd, GWL_STYLE, st & ~WS_MAXIMIZEBOX)
        if u.IsZoomed(hwnd):
            u.ShowWindow(hwnd, 9)  # SW_RESTORE

        sc = norm_scale(ui_scale) / 100.0 * _dpi(u, hwnd) / 96.0
        max_w, max_h = int(BASE_MAX[0] * sc), int(BASE_MAX[1] * sc)
        wa = _work_area(u, hwnd)
        if wa:
            max_w, max_h = min(max_w, wa[2]), min(max_h, wa[3])
        _set_form_limits(window, max_w, max_h)

        r = wintypes.RECT()
        u.GetWindowRect(hwnd, ctypes.byref(r))
        x, y, w, h = r.left, r.top, r.right - r.left, r.bottom - r.top

        if geom and len(geom) == 4:
            gr = wintypes.RECT(int(geom[0]), int(geom[1]),
                               int(geom[0]) + int(geom[2]), int(geom[1]) + int(geom[3]))
            if u.MonitorFromRect(ctypes.byref(gr), MONITOR_DEFAULTTONULL):
                x, y, w, h = (int(v) for v in geom)

        if resize_ratio:
            cx, cy = x + w // 2, y + h // 2
            w, h = int(w * resize_ratio), int(h * resize_ratio)
            x, y = cx - w // 2, cy - h // 2

        w, h = min(w, max_w), min(h, max_h)
        if wa:  # giữ cửa sổ nằm trong vùng làm việc của màn hiện tại
            x = max(wa[0], min(x, wa[0] + wa[2] - w))
            y = max(wa[1], min(y, wa[1] + wa[3] - h))
        u.SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)
    except Exception:
        pass
