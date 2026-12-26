//! Chan WM_ENDSESSION lap long tren cua so an cua tao.

use crate::window_state::{EndSessionAction, WindowExit};
use std::cell::Cell;
use std::ptr;
use std::rc::Rc;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, TRUE, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetClassNameW, WM_ENDSESSION, WM_NCDESTROY,
};

struct Context {
    busy: Cell<bool>,
    exit: Arc<WindowExit>,
    post_quit: Box<dyn Fn()>,
}

#[doc(hidden)]
pub struct EndSessionHook {
    hwnd: HWND,
    context: Rc<Context>,
}

impl EndSessionHook {
    /// Cai tren cung luong voi EventLoop, ngay sau khi tao no.
    pub fn install(exit: Arc<WindowExit>, post_quit: impl Fn() + 'static) -> Option<Self> {
        let mut hwnd: HWND = ptr::null_mut();
        // SAFETY: callback chi ghi vao bien cuc bo trong luc EnumThreadWindows chay.
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(find_tao_target),
                &mut hwnd as *mut HWND as LPARAM,
            );
        }
        if hwnd.is_null() {
            return None;
        }

        let context = Rc::new(Context {
            busy: Cell::new(false),
            exit,
            post_quit: Box::new(post_quit),
        });
        // Subclass so huu mot ref rieng den WM_NCDESTROY, ke ca khi handle nay da drop.
        let data = Rc::into_raw(Rc::clone(&context));
        // SAFETY: hwnd thuoc luong nay va data con song trong suot doi subclass.
        if unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), 0, data as usize) } == 0 {
            // SAFETY: cai that bai, subclass chua nhan quyen so huu.
            drop(unsafe { Rc::from_raw(data) });
            return None;
        }
        Some(Self { hwnd, context })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn enter(&self) -> BusyGuard<'_> {
        let busy = &self.context.busy;
        BusyGuard {
            busy,
            previous: busy.replace(true),
        }
    }
}

pub struct BusyGuard<'a> {
    busy: &'a Cell<bool>,
    previous: bool,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.busy.set(self.previous);
    }
}

unsafe extern "system" fn find_tao_target(hwnd: HWND, result: LPARAM) -> i32 {
    let mut name = [0u16; 64];
    // SAFETY: buffer co du cho va result tro vao HWND cua EnumThreadWindows.
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) } as usize;
    if name[..len]
        .iter()
        .copied()
        .eq(b"Tao Thread Event Target".iter().copied().map(u16::from))
    {
        unsafe { *(result as *mut HWND) = hwnd };
        return 0;
    }
    1
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let data = data as *const Context;
    if msg == WM_NCDESTROY {
        // SAFETY: day la callback cua subclass dang duoc go tren luong so huu hwnd.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass_proc), id);
            drop(Rc::from_raw(data));
        }
    } else if msg == WM_ENDSESSION && wparam == TRUE as WPARAM {
        // SAFETY: subclass dang giu mot ref. Giu them mot ref qua callback
        // phong truong hop callback lam huy cua so.
        let context = unsafe {
            Rc::increment_strong_count(data);
            Rc::from_raw(data)
        };
        match context.exit.endsession_action(context.busy.get()) {
            EndSessionAction::Forward => {}
            EndSessionAction::RequestQuit => {
                context.exit.request(|| (context.post_quit)());
                return 0;
            }
            EndSessionAction::Ignore => return 0,
        }
    }
    // SAFETY: chuyen tiep nguyen ven tin hien tai trong chuoi subclass.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
