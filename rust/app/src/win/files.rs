//! Hop thoai chon tep Windows (GetOpenFileNameW).
//! Chay tren luong rieng de khong chan UI thread; khong doi thu muc lam viec.

use crate::backend::files::FilePicker;
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::ptr;
use std::thread;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

pub struct WindowsPicker;

impl FilePicker for WindowsPicker {
    fn pick(&self, title: &str, file_types: &[String]) -> Option<String> {
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let filter_w = build_filter(file_types);
        let owner = crate::backend::files::parent_hwnd();
        // Chay hop thoai tren luong rieng, join de lay ket qua
        let handle = thread::Builder::new()
            .name("astryx-file-dialog".to_string())
            .spawn(move || pick_on_thread(&title_w, &filter_w, owner))
            .ok()?;
        handle.join().ok()?
    }
}

/// Tach "Mo ta (*.png;*.jpg)" thanh (mo ta, mau). Khong co ngoac thi mau "*.*".
fn split_type(item: &str) -> (String, String) {
    if let Some(open) = item.rfind('(') {
        if let Some(rel_close) = item[open..].find(')') {
            let close = open + rel_close;
            let desc = item[..open].trim().to_string();
            let pat = item[open + 1..close].trim();
            let pat = if pat.is_empty() { "*.*" } else { pat };
            let desc = if desc.is_empty() {
                pat.to_string()
            } else {
                desc
            };
            return (desc, pat.to_string());
        }
    }
    let desc = item.trim();
    let desc = if desc.is_empty() {
        "*.*".to_string()
    } else {
        desc.to_string()
    };
    (desc, "*.*".to_string())
}

/// Dung lpstrFilter: moi muc "mo ta\0mau\0", ket thuc bang "\0\0".
fn build_filter(file_types: &[String]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    for item in file_types {
        let (desc, pat) = split_type(item);
        out.extend(desc.encode_utf16());
        out.push(0);
        out.extend(pat.encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.extend("Tat ca (*.*)".encode_utf16());
        out.push(0);
        out.extend("*.*".encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

fn pick_on_thread(title: &[u16], filter: &[u16], owner: isize) -> Option<String> {
    const BUF_LEN: usize = 32768;
    let mut buf: Vec<u16> = vec![0; BUF_LEN];
    let mut ofn = OPENFILENAMEW::default();
    // unsafe: dien struct Win32; cac con tro song trong lenh goi
    unsafe {
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner as *mut core::ffi::c_void;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = BUF_LEN as u32;
        ofn.lpstrTitle = if title.len() <= 1 {
            ptr::null()
        } else {
            title.as_ptr()
        };
        ofn.Flags = OFN_NOCHANGEDIR
            | OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    OsString::from_wide(&buf[..len]).into_string().ok()
}
