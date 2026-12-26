//! Toa do cua so (Win32): doc/ghi `win_geom` [x, y, w, h] theo pixel vat ly.

use std::mem::size_of;
use std::ptr;

fn hwnd_of(hwnd: isize) -> windows_sys::Win32::Foundation::HWND {
    hwnd as windows_sys::Win32::Foundation::HWND
}

/// DPI cua man chua cua so (96 neu khong doc duoc).
pub fn dpi(hwnd: isize) -> u32 {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    if hwnd == 0 {
        return 96;
    }
    // SAFETY: hwnd la cua so cua tien trinh; GetDpiForWindow chi doc.
    let d = unsafe { GetDpiForWindow(hwnd_of(hwnd)) };
    if d == 0 {
        96
    } else {
        d
    }
}

fn monitor_work_area(
    mon: windows_sys::Win32::Graphics::Gdi::HMONITOR,
) -> Option<[i32; 4]> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    if mon.is_null() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        rcWork: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        dwFlags: 0,
    };
    // SAFETY: mi.cbSize da dat; mon hop le tu MonitorFrom*.
    let got = unsafe { GetMonitorInfoW(mon, &mut mi) };
    if got == 0 {
        return None;
    }
    let wa = mi.rcWork;
    let w = wa.right - wa.left;
    let h = wa.bottom - wa.top;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some([wa.left, wa.top, w, h])
}

fn monitor_dpi(mon: windows_sys::Win32::Graphics::Gdi::HMONITOR) -> Option<u32> {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    if mon.is_null() {
        return None;
    }
    let mut dx: u32 = 0;
    let mut dy: u32 = 0;
    // SAFETY: mon hop le tu MonitorFrom*; dx/dy la con tro hop le; ham chi doc.
    let hr = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    if hr == 0 && dx > 0 {
        Some(dx)
    } else {
        None
    }
}

/// Vung lam viec cua man dang chua cua so, dang [x, y, w, h].
pub fn work_area(hwnd: isize) -> Option<[i32; 4]> {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
    if hwnd == 0 {
        return None;
    }
    // SAFETY: hwnd hop le; MonitorFromWindow chi doc.
    let mon = unsafe { MonitorFromWindow(hwnd_of(hwnd), MONITOR_DEFAULTTONEAREST) };
    monitor_work_area(mon)
}

/// Vung lam viec cua man chua hinh chu nhat `rect` (None neu khong man nao chua).
pub fn work_area_for_rect(rect: [i32; 4]) -> Option<[i32; 4]> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
    if rect[2] <= 0 || rect[3] <= 0 {
        return None;
    }
    let rc = RECT {
        left: rect[0],
        top: rect[1],
        right: rect[0].saturating_add(rect[2]),
        bottom: rect[1].saturating_add(rect[3]),
    };
    // SAFETY: rc la struct hop le; MonitorFromRect chi doc.
    let mon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONULL) };
    monitor_work_area(mon)
}

/// DPI + vung lam viec cua man chua `rect` (None neu `rect` nam ngoai moi man hinh,
/// giong `MonitorFromRect(MONITOR_DEFAULTTONULL)` cua win_guard Python).
pub fn monitor_info_for_rect(rect: [i32; 4]) -> Option<(u32, [i32; 4])> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
    if rect[2] <= 0 || rect[3] <= 0 {
        return None;
    }
    let rc = RECT {
        left: rect[0],
        top: rect[1],
        right: rect[0].saturating_add(rect[2]),
        bottom: rect[1].saturating_add(rect[3]),
    };
    // SAFETY: rc la struct hop le; MonitorFromRect chi doc.
    let mon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONULL) };
    if mon.is_null() {
        return None;
    }
    let work = monitor_work_area(mon)?;
    let dpi = monitor_dpi(mon).unwrap_or(96);
    Some((dpi, work))
}

/// Dat cua so vao hinh chu nhat [x, y, w, h] (loi Win32 bi bo qua).
pub fn set_rect(hwnd: isize, rect: [i32; 4]) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    if hwnd == 0 {
        return;
    }
    let [x, y, w, h] = rect;
    if w <= 0 || h <= 0 {
        return;
    }
    // SAFETY: hwnd hop le; SetWindowPos chi doi vi tri/co cua so.
    unsafe {
        SetWindowPos(
            hwnd_of(hwnd),
            ptr::null_mut(),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Doc hinh chu nhat cua so [x, y, w, h].
pub fn get_rect(hwnd: isize) -> Option<[i32; 4]> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    if hwnd == 0 {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: hwnd la cua so cua tien trinh; r la struct da cap phat.
    let ok = unsafe { GetWindowRect(hwnd_of(hwnd), &mut r) };
    if ok == 0 {
        return None;
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some([r.left, r.top, w, h])
}

/// Cua so dang o trang thai binh thuong (khong thu nho, khong phong to).
pub fn is_normal(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};
    if hwnd == 0 {
        return true;
    }
    // SAFETY: hwnd hop le; hai ham chi doc trang thai cua so.
    unsafe { IsIconic(hwnd_of(hwnd)) == 0 && IsZoomed(hwnd_of(hwnd)) == 0 }
}

/// Bat dau keo cua so kieu native giong `win_guard.py begin_drag`:
/// GetCursorPos -> ReleaseCapture -> PostMessageW(WM_NCLBUTTONDOWN, HTCAPTION, lparam
/// dong goi theo gia tri). Tra true neu da gui (hwnd hop le).
pub fn begin_drag(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::{POINT, WPARAM};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, PostMessageW, HTCAPTION, WM_NCLBUTTONDOWN,
    };
    if hwnd == 0 {
        return false;
    }
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: pt hop le; GetCursorPos chi doc con tro.
    unsafe {
        GetCursorPos(&mut pt);
    }
    let lparam = crate::window_scale::drag_lparam(pt.x, pt.y);
    // SAFETY: hwnd hop le; ReleaseCapture/PostMessageW chi gui message cho cua so.
    unsafe {
        ReleaseCapture();
        PostMessageW(
            hwnd_of(hwnd),
            WM_NCLBUTTONDOWN,
            HTCAPTION as WPARAM,
            lparam,
        );
    }
    true
}

/// Khoi phuc vi tri/co da nho, gio trong vung lam viec cua man chua no.
/// Neu toa do nam ngoai moi man hinh thi khong lam gi (giong win_guard Python).
pub fn restore(hwnd: isize, geom: [i32; 4]) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    if hwnd == 0 {
        return;
    }
    let [x, y, w, h] = geom;
    if w <= 0 || h <= 0 {
        return;
    }
    let rc = RECT {
        left: x,
        top: y,
        right: x.saturating_add(w),
        bottom: y.saturating_add(h),
    };
    // SAFETY: rc la struct hop le; MonitorFromRect chi doc.
    let mon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONULL) };
    if mon.is_null() {
        return;
    }
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        rcWork: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        dwFlags: 0,
    };
    // SAFETY: mi.cbSize da dat; mon hop le tu MonitorFromRect.
    let got = unsafe { GetMonitorInfoW(mon, &mut mi) };
    let (mut nx, mut ny, mut nw, mut nh) = (x, y, w, h);
    if got != 0 {
        let wa = mi.rcWork;
        let ww = wa.right - wa.left;
        let wh = wa.bottom - wa.top;
        if ww > 0 && wh > 0 {
            if nw > ww {
                nw = ww;
            }
            if nh > wh {
                nh = wh;
            }
            if nx < wa.left {
                nx = wa.left;
            }
            if ny < wa.top {
                ny = wa.top;
            }
            if nx + nw > wa.right {
                nx = wa.right - nw;
            }
            if ny + nh > wa.bottom {
                ny = wa.bottom - nh;
            }
        }
    }
    // SAFETY: hwnd hop le; cac toa do da tinh trong pham vi i32.
    unsafe {
        SetWindowPos(
            hwnd_of(hwnd),
            ptr::null_mut(),
            nx,
            ny,
            nw,
            nh,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

/// Dua cua so len truoc (nhu `_Win32WindowChrome.bring_to_front`).
pub fn bring_to_front(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE};
    if hwnd == 0 {
        return;
    }
    // SAFETY: hwnd hop le; hai ham chi thay doi trang thai cua so cua tien trinh.
    unsafe {
        ShowWindow(hwnd_of(hwnd), SW_RESTORE);
        SetForegroundWindow(hwnd_of(hwnd));
    }
}
