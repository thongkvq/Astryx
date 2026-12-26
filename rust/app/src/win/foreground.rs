//! Cua so phia truoc: PID, lop cua so, co phu kin man hinh, giong `_foreground` ben Python.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};

/// Cac lop cua so phu kin man hinh nhung khong phai game.
pub const SHELL_CLASSES: [&str; 6] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "LockScreenBackstopFrame",
];

const _: () = assert!(core::mem::size_of::<RECT>() == 16);
const _: () = assert!(core::mem::size_of::<MONITORINFO>() == 40);

/// (pid, co phu kin man hinh) cua cua so phia truoc, hoac (None, false).
pub fn foreground() -> (Option<u32>, bool) {
    let Some(hwnd) = foreground_hwnd() else {
        return (None, false);
    };
    let pid = process_id(hwnd);

    if let Some(class) = class_name(hwnd) {
        if SHELL_CLASSES.iter().any(|name| *name == class.as_str()) {
            return (pid, false);
        }
    }

    let Some(rect) = window_rect(hwnd) else {
        return (pid, false);
    };
    let Some(monitor) = monitor_rect(hwnd) else {
        return (pid, false);
    };

    let full = rect.left <= monitor.left
        && rect.top <= monitor.top
        && rect.right >= monitor.right
        && rect.bottom >= monitor.bottom;
    (pid, full)
}

fn foreground_hwnd() -> Option<HWND> {
    // An toan: GetForegroundWindow khong can tham so; tra hwnd hoac null.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        None
    } else {
        Some(hwnd)
    }
}

fn process_id(hwnd: HWND) -> Option<u32> {
    let mut pid: u32 = 0;
    // An toan: hwnd la handle cua so hop le, pid la bien cuc bo dung kich thuoc u32.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid as *mut u32);
    }
    if pid == 0 {
        None
    } else {
        Some(pid)
    }
}

fn class_name(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 128];
    // An toan: hwnd hop le; buf co 128 phan tu va n=128 khong vuot bo dem.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return None;
    }
    let len = len as usize;
    if len >= buf.len() {
        return None;
    }
    // Kiem null terminator trong pham vi da ghi; khong doc ngoai bo dem.
    let end = buf[..=len].iter().position(|&c| c == 0)?;
    String::from_utf16(&buf[..end]).ok()
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // An toan: hwnd hop le, rect la bien cuc bo dung kieu RECT.
    let ok = unsafe { GetWindowRect(hwnd, &mut rect as *mut RECT) };
    if ok == 0 {
        None
    } else {
        Some(rect)
    }
}

fn monitor_rect(hwnd: HWND) -> Option<RECT> {
    // An toan: hwnd hop le; MONITOR_DEFAULTTONEAREST luon tra handle monitor gan nhat hoac null.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: core::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // An toan: monitor hop le; info da dat cbSize va la bien cuc bo song suot cuoc goi.
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info as *mut MONITORINFO) };
    if ok == 0 {
        None
    } else {
        Some(info.rcMonitor)
    }
}
