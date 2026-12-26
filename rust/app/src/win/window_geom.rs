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
