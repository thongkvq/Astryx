//! Bo chon tep (trait de test gia; Windows dung GetOpenFileNameW).

use super::Controller;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

pub trait FilePicker: Send + Sync {
    fn pick(&self, _title: &str, _file_types: &[String]) -> Option<String>;
}

pub struct NoPicker;

impl FilePicker for NoPicker {
    fn pick(&self, _title: &str, _file_types: &[String]) -> Option<String> {
        None
    }
}

pub fn default_picker() -> Arc<dyn FilePicker> {
    #[cfg(windows)]
    {
        Arc::new(crate::win::files::WindowsPicker)
    }
    #[cfg(not(windows))]
    {
        Arc::new(NoPicker)
    }
}

static PARENT_HWND: AtomicIsize = AtomicIsize::new(0);

/// Luu HWND cua cua so app de lam cha cho hop thoai chon tep.
pub fn set_parent_hwnd(hwnd: isize) {
    PARENT_HWND.store(hwnd, Ordering::Release);
}

pub fn parent_hwnd() -> isize {
    PARENT_HWND.load(Ordering::Acquire)
}

impl Controller {
    pub fn pick_file(&self, title: &str, file_types: &[String]) -> Option<String> {
        let p = match self.picker.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        };
        p.pick(title, file_types)
    }
}
